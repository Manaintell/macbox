/* macbox compat2 - NSURLSession for Darling, on top of libcurl.
 * SPDX-License-Identifier: MIT OR Apache-2.0
 * Written from scratch for macbox from the public NSURLSession documentation. No Apple, Darling
 * or curl source is used. libcurl (curl licence, MIT-style) is opened at run time from Darling's
 * prefix; it uses LibreSSL (ISC/OpenSSL licences) for TLS and zlib for content decoding.
 *
 * Darling's CFNetwork exports NSURLSession, NSURLSessionConfiguration and the task classes, but
 * only as data holders: +sharedSession and +defaultSessionConfiguration throw, and no task can
 * be created or resumed. compat2 replaces the class factory methods so they hand out instances of
 * private subclasses (MBXURLSession, MBXURLSessionConfiguration, MBXDataTask, MBXUploadTask,
 * MBXDownloadTask). The subclasses keep their own state, so `isKindOfClass:` checks against the
 * public classes still hold.
 *
 * Model: every resumed task runs one blocking curl transfer on a private concurrent GCD queue.
 * Everything the app sees (completion handlers and delegate callbacks) runs on the session's
 * delegate queue, a serial NSOperationQueue unless the app passed one, as on macOS. */
#import "MBXCommon.h"
#import "../include/MacboxCompat2.h"
#import "mbx_curl.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <pthread.h>
#include <sys/stat.h>

static mbx_curl_api C;
static NSString *const kFailingURLKey = @"NSErrorFailingURLKey";
static NSString *const kFailingURLStringKey = @"NSErrorFailingURLStringKey";

/* ------------------------------------------------------------------------------------------ */
#pragma mark libcurl loading

static const char *mbx_ca_bundle(void) {
    static const char *found;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        const char *env = getenv("MACBOX_CA_BUNDLE");
        const char *cands[] = {
            env,
            "/Volumes/SystemRoot/etc/ssl/certs/ca-certificates.crt", /* Debian/Ubuntu host */
            "/Volumes/SystemRoot/etc/pki/tls/certs/ca-bundle.crt",   /* Fedora/RHEL host */
            "/Volumes/SystemRoot/etc/ssl/cert.pem",                  /* Alpine/Arch host */
            "/private/etc/ssl/cert.pem",
            "/etc/ssl/cert.pem",
            NULL};
        for (unsigned i = 0; i < sizeof cands / sizeof *cands; i++) {
            struct stat st;
            if (cands[i] && *cands[i] && stat(cands[i], &st) == 0 && st.st_size > 0) { found = cands[i]; break; }
        }
        MBX_LOG("CA bundle: %s", found ? found : "(none; libcurl default)");
    });
    return found;
}

static BOOL mbx_curl_load(void) {
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        const char *paths[] = {getenv("MACBOX_LIBCURL"), "/usr/lib/libcurl.4.dylib", "/usr/lib/libcurl.dylib", NULL};
        void *h = NULL;
        for (unsigned i = 0; i < sizeof paths / sizeof *paths && !h; i++)
            if (paths[i]) h = dlopen(paths[i], MBX_RTLD_NOW | MBX_RTLD_LOCAL);
        if (!h) { MBX_LOG("libcurl not found: %s", dlerror()); return; }
#define SYM(field, name) C.field = (__typeof__(C.field))dlsym(h, name)
        SYM(global_init, "curl_global_init");
        SYM(global_sslset, "curl_global_sslset");
        SYM(easy_init, "curl_easy_init");
        SYM(easy_setopt, "curl_easy_setopt");
        SYM(easy_perform, "curl_easy_perform");
        SYM(easy_getinfo, "curl_easy_getinfo");
        SYM(easy_cleanup, "curl_easy_cleanup");
        SYM(easy_strerror, "curl_easy_strerror");
        SYM(slist_append, "curl_slist_append");
        SYM(slist_free_all, "curl_slist_free_all");
        SYM(share_init, "curl_share_init");
        SYM(share_setopt, "curl_share_setopt");
        SYM(share_cleanup, "curl_share_cleanup");
        SYM(version, "curl_version");
#undef SYM
        if (!C.global_init || !C.easy_init || !C.easy_setopt || !C.easy_perform || !C.easy_getinfo ||
            !C.easy_cleanup || !C.slist_append || !C.slist_free_all) { MBX_LOG("libcurl lacks symbols"); return; }
        /* Darling's libcurl is built with SecureTransport and LibreSSL; Darling's Security
         * framework cannot do TLS, so pick the OpenSSL-compatible backend before init. */
        if (C.global_sslset) {
            int rc = C.global_sslset(MBX_CURLSSLBACKEND_OPENSSL, NULL, NULL);
            MBX_LOG("curl_global_sslset(openssl) = %d", rc);
        }
        C.global_init(MBX_CURL_GLOBAL_ALL);
        C.loaded = 1;
        MBX_LOG("using %s", C.version ? C.version() : "libcurl");
    });
    return C.loaded;
}

/* ------------------------------------------------------------------------------------------ */
#pragma mark Errors

static NSString *mbx_url_error_text(NSInteger code) {
    switch (code) {
    case NSURLErrorCancelled: return @"cancelled";
    case NSURLErrorBadURL: return @"unsupported URL";
    case NSURLErrorTimedOut: return @"The request timed out.";
    case NSURLErrorUnsupportedURL: return @"unsupported URL";
    case NSURLErrorCannotFindHost: return @"A server with the specified hostname could not be found.";
    case NSURLErrorCannotConnectToHost: return @"Could not connect to the server.";
    case NSURLErrorNetworkConnectionLost: return @"The network connection was lost.";
    case NSURLErrorHTTPTooManyRedirects: return @"too many HTTP redirects";
    case NSURLErrorBadServerResponse: return @"The operation couldn’t be completed. (NSURLErrorDomain error -1011.)";
    case NSURLErrorCannotDecodeContentData: return @"cannot decode raw data";
    case NSURLErrorFileDoesNotExist: return @"The requested URL was not found on this server.";
    case NSURLErrorSecureConnectionFailed: return @"An SSL error has occurred and a secure connection to the server cannot be made.";
    case NSURLErrorServerCertificateUntrusted: return @"The certificate for this server is invalid.";
    case NSURLErrorCannotWriteToFile: return @"cannot write to file";
    default: return [NSString stringWithFormat:@"The operation couldn’t be completed. (NSURLErrorDomain error %ld.)", (long)code];
    }
}

static NSError *mbx_url_error(NSInteger code, NSURL *url, NSString *detail) {
    NSMutableDictionary *ui = [NSMutableDictionary dictionary];
    ui[NSLocalizedDescriptionKey] = mbx_url_error_text(code);
    if (url) { ui[kFailingURLKey] = url; ui[kFailingURLStringKey] = url.absoluteString ?: @""; }
    if (detail.length) ui[@"_kCFStreamErrorDescriptionKey"] = detail; /* diagnostic only */
    return [NSError errorWithDomain:NSURLErrorDomain code:code userInfo:ui];
}

static NSInteger mbx_map_curl(CURLcode rc) {
    switch (rc) {
    case MBX_CURLE_UNSUPPORTED_PROTOCOL: return NSURLErrorUnsupportedURL;
    case MBX_CURLE_URL_MALFORMAT: return NSURLErrorBadURL;
    case MBX_CURLE_COULDNT_RESOLVE_PROXY:
    case MBX_CURLE_COULDNT_RESOLVE_HOST: return NSURLErrorCannotFindHost;
    case MBX_CURLE_COULDNT_CONNECT: return NSURLErrorCannotConnectToHost;
    case MBX_CURLE_OPERATION_TIMEDOUT: return NSURLErrorTimedOut;
    case MBX_CURLE_TOO_MANY_REDIRECTS: return NSURLErrorHTTPTooManyRedirects;
    case MBX_CURLE_GOT_NOTHING: return NSURLErrorNetworkConnectionLost;
    case MBX_CURLE_PARTIAL_FILE:
    case MBX_CURLE_SEND_ERROR:
    case MBX_CURLE_RECV_ERROR:
    case MBX_CURLE_HTTP2:
    case MBX_CURLE_HTTP2_STREAM: return NSURLErrorNetworkConnectionLost;
    case MBX_CURLE_WEIRD_SERVER_REPLY: return NSURLErrorBadServerResponse;
    case MBX_CURLE_BAD_CONTENT_ENCODING: return NSURLErrorCannotDecodeContentData;
    case MBX_CURLE_FILE_COULDNT_READ_FILE: return NSURLErrorFileDoesNotExist;
    case MBX_CURLE_PEER_FAILED_VERIFICATION: return NSURLErrorServerCertificateUntrusted;
    case MBX_CURLE_SSL_CONNECT_ERROR:
    case MBX_CURLE_SSL_CERTPROBLEM:
    case MBX_CURLE_SSL_CIPHER:
    case MBX_CURLE_SSL_CACERT_BADFILE: return NSURLErrorSecureConnectionFailed;
    case MBX_CURLE_ABORTED_BY_CALLBACK: return NSURLErrorCancelled;
    case MBX_CURLE_WRITE_ERROR: return NSURLErrorCannotWriteToFile;
    default: return NSURLErrorUnknown;
    }
}

/* ------------------------------------------------------------------------------------------ */
#pragma mark Response

/* NSHTTPURLResponse subclass with its own storage (Darling's keeps its state in a CFURLResponse
 * that cannot be built from parts reliably). */
@interface MBXHTTPURLResponse : NSHTTPURLResponse {
@public
    NSURL *_url;
    NSInteger _status;
    NSDictionary *_headers;
    NSString *_mime, *_encoding;
    long long _length;
}
@end

static NSString *mbx_header(NSDictionary *h, NSString *name) {
    for (NSString *k in h)
        if ([k caseInsensitiveCompare:name] == NSOrderedSame) return h[k];
    return nil;
}

static NSString *mbx_canonical_header_name(NSString *name) {
    /* HTTP/2 delivers lowercase names; macOS reports them in Title-Case. HTTP/1.x names keep
     * the server's spelling unless they are all lowercase. */
    if (![name isEqualToString:name.lowercaseString]) return name;
    NSMutableArray *parts = [[name componentsSeparatedByString:@"-"] mutableCopy];
    for (NSUInteger i = 0; i < parts.count; i++) {
        NSString *p = parts[i];
        if (p.length) parts[i] = [[[p substringToIndex:1] uppercaseString] stringByAppendingString:[p substringFromIndex:1]];
    }
    return [parts componentsJoinedByString:@"-"];
}

@implementation MBXHTTPURLResponse
- (instancetype)mbx_initWithURL:(NSURL *)url status:(NSInteger)status headers:(NSDictionary *)headers {
    /* Deliberately no [super init...]: every accessor is overridden, and Darling's initializers
     * build a CFURLResponse we do not use. The object is zero-filled by alloc. */
    _url = [url copy];
    _status = status;
    _headers = [headers copy] ?: @{};
    NSString *ct = mbx_header(_headers, @"Content-Type");
    if (ct) {
        NSArray *parts = [ct componentsSeparatedByString:@";"];
        _mime = [[parts[0] stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet] lowercaseString];
        for (NSUInteger i = 1; i < parts.count; i++) {
            NSString *p = [parts[i] stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet];
            if ([p.lowercaseString hasPrefix:@"charset="]) {
                _encoding = [[p substringFromIndex:8] stringByTrimmingCharactersInSet:[NSCharacterSet characterSetWithCharactersInString:@"\"' "]];
            }
        }
    }
    if (!_mime.length) _mime = nil;
    NSString *cl = mbx_header(_headers, @"Content-Length");
    NSString *ce = mbx_header(_headers, @"Content-Encoding");
    _length = (cl && !(ce.length && ![ce.lowercaseString isEqualToString:@"identity"])) ? cl.longLongValue : -1;
    return self;
}
- (NSURL *)URL { return _url; }
- (NSInteger)statusCode { return _status; }
- (NSDictionary *)allHeaderFields { return _headers; }
- (NSString *)valueForHTTPHeaderField:(NSString *)f { return mbx_header(_headers, f); }
- (NSString *)MIMEType { return _mime; }
- (NSString *)textEncodingName { return _encoding; }
- (long long)expectedContentLength { return _length; }
- (NSString *)suggestedFilename {
    NSString *cd = mbx_header(_headers, @"Content-Disposition");
    NSRange r = cd ? [cd rangeOfString:@"filename=" options:NSCaseInsensitiveSearch] : NSMakeRange(NSNotFound, 0);
    if (r.location != NSNotFound) {
        NSString *f = [[cd substringFromIndex:NSMaxRange(r)] componentsSeparatedByString:@";"][0];
        f = [f stringByTrimmingCharactersInSet:[NSCharacterSet characterSetWithCharactersInString:@"\"' "]];
        if (f.length) return f.lastPathComponent;
    }
    NSString *last = _url.path.lastPathComponent;
    if (!last.length || [last isEqualToString:@"/"]) last = @"Unknown";
    /* like macOS, add the extension of the MIME type when the name has none */
    NSDictionary *ext = @{ @"application/json" : @"json", @"text/plain" : @"txt", @"text/html" : @"html", @"text/xml" : @"xml",
                           @"application/xml" : @"xml", @"image/png" : @"png", @"image/jpeg" : @"jpeg", @"image/gif" : @"gif",
                           @"application/pdf" : @"pdf", @"text/css" : @"css", @"application/zip" : @"zip" };
    if (!last.pathExtension.length && ext[_mime]) last = [last stringByAppendingPathExtension:ext[_mime]];
    return last;
}
- (id)copyWithZone:(NSZone *)z { return self; }
- (void)encodeWithCoder:(NSCoder *)c {
    [(id)c encodeObject:_url forKey:@"mbxURL"];
    [(id)c encodeInteger:_status forKey:@"mbxStatus"];
    [(id)c encodeObject:_headers forKey:@"mbxHeaders"];
}
- (instancetype)initWithCoder:(NSCoder *)c {
    return [self mbx_initWithURL:[(id)c decodeObjectForKey:@"mbxURL"] status:[(id)c decodeIntegerForKey:@"mbxStatus"] headers:[(id)c decodeObjectForKey:@"mbxHeaders"]];
}
- (NSString *)description {
    return [NSString stringWithFormat:@"<NSHTTPURLResponse: %p> { URL: %@ } { Status Code: %ld, Headers %@ }", self, _url, (long)_status, _headers];
}
@end

/* Plain NSURLResponse for file: URLs. */
@interface MBXURLResponse : NSURLResponse {
    NSURL *_url; NSString *_mime; long long _length;
}
@end
@implementation MBXURLResponse
- (instancetype)mbx_initWithURL:(NSURL *)url mime:(NSString *)mime length:(long long)len {
    _url = url; _mime = mime; _length = len; return self;
}
- (NSURL *)URL { return _url; }
- (NSString *)MIMEType { return _mime; }
- (NSString *)textEncodingName { return nil; }
- (long long)expectedContentLength { return _length; }
- (NSString *)suggestedFilename { return _url.lastPathComponent ?: @"Unknown"; }
- (id)copyWithZone:(NSZone *)z { return self; }
@end

static NSString *mbx_mime_for_extension(NSString *ext) {
    NSDictionary *m = @{ @"txt" : @"text/plain", @"html" : @"text/html", @"htm" : @"text/html", @"json" : @"application/json",
                         @"xml" : @"text/xml", @"png" : @"image/png", @"jpg" : @"image/jpeg", @"jpeg" : @"image/jpeg",
                         @"gif" : @"image/gif", @"pdf" : @"application/pdf", @"css" : @"text/css", @"js" : @"text/javascript" };
    return m[ext.lowercaseString] ?: @"application/octet-stream";
}

/* ------------------------------------------------------------------------------------------ */
#pragma mark Configuration

@interface MBXURLSessionConfiguration : NSURLSessionConfiguration {
@public
    NSString *_mbxIdentifier;
    BOOL _ephemeral, _waits;
}
@end
@implementation MBXURLSessionConfiguration
- (instancetype)mbx_initDefaults {
    /* Darling's NSURLSessionConfiguration accessors are plain ivar accessors; set macOS defaults. */
    self.requestCachePolicy = NSURLRequestUseProtocolCachePolicy;
    self.timeoutIntervalForRequest = 60;
    self.timeoutIntervalForResource = 604800;
    self.allowsCellularAccess = YES;
    self.HTTPShouldUsePipelining = NO;
    self.HTTPShouldSetCookies = YES;
    self.HTTPCookieAcceptPolicy = NSHTTPCookieAcceptPolicyOnlyFromMainDocumentDomain;
    self.HTTPMaximumConnectionsPerHost = 6;
    return self;
}
- (NSString *)identifier { return _mbxIdentifier; }
- (BOOL)waitsForConnectivity { return _waits; }
- (void)setWaitsForConnectivity:(BOOL)w { _waits = w; }
- (id)copyWithZone:(NSZone *)zone {
    MBXURLSessionConfiguration *c = [[MBXURLSessionConfiguration alloc] init];
    c->_mbxIdentifier = [_mbxIdentifier copy];
    c->_ephemeral = _ephemeral; c->_waits = _waits;
    c.requestCachePolicy = self.requestCachePolicy;
    c.timeoutIntervalForRequest = self.timeoutIntervalForRequest;
    c.timeoutIntervalForResource = self.timeoutIntervalForResource;
    c.allowsCellularAccess = self.allowsCellularAccess;
    c.discretionary = self.discretionary;
    c.HTTPShouldUsePipelining = self.HTTPShouldUsePipelining;
    c.HTTPShouldSetCookies = self.HTTPShouldSetCookies;
    c.HTTPCookieAcceptPolicy = self.HTTPCookieAcceptPolicy;
    c.HTTPAdditionalHeaders = self.HTTPAdditionalHeaders;
    c.HTTPMaximumConnectionsPerHost = self.HTTPMaximumConnectionsPerHost;
    c.connectionProxyDictionary = self.connectionProxyDictionary;
    c.protocolClasses = self.protocolClasses;
    return c;
}
- (NSString *)description { return [NSString stringWithFormat:@"<NSURLSessionConfiguration: %p>%@", self, _ephemeral ? @" ephemeral" : @""]; }
@end

static id cfg_default(Class self, SEL _cmd) { return [[[MBXURLSessionConfiguration alloc] init] mbx_initDefaults]; }
static id cfg_ephemeral(Class self, SEL _cmd) {
    MBXURLSessionConfiguration *c = [[[MBXURLSessionConfiguration alloc] init] mbx_initDefaults];
    c->_ephemeral = YES;
    return c;
}
static id cfg_background(Class self, SEL _cmd, NSString *ident) {
    MBXURLSessionConfiguration *c = [[[MBXURLSessionConfiguration alloc] init] mbx_initDefaults];
    c->_mbxIdentifier = [ident copy];
    return c;
}

/* ------------------------------------------------------------------------------------------ */
#pragma mark Session and task declarations

typedef void (^MBXDataCompletion)(NSData *, NSURLResponse *, NSError *);
typedef void (^MBXDownloadCompletion)(NSURL *, NSURLResponse *, NSError *);
typedef NS_ENUM(int, MBXTaskKind) { MBXKindData, MBXKindUpload, MBXKindDownload };

@class MBXTaskCore;
@interface MBXURLSession : NSURLSession {
@public
    NSURLSessionConfiguration *_cfg;
    id _del;
    NSOperationQueue *_dq;
    NSString *_desc;
    NSMutableArray *_tasks;
    NSUInteger _nextID;
    BOOL _invalidating, _shared;
    CURLSH *_share;
    pthread_mutex_t _shareLock;
}
- (NSURLSessionTask *)mbx_taskOfKind:(MBXTaskKind)kind request:(NSURLRequest *)req body:(NSData *)body file:(NSURL *)file
                            dataCH:(MBXDataCompletion)dch downloadCH:(MBXDownloadCompletion)dlch;
- (void)mbx_taskFinished:(NSURLSessionTask *)task;
- (void)mbx_deliver:(void (^)(void))block;
- (void)mbx_deliverAndWait:(void (^)(void))block;
@end

@interface MBXTaskCore : NSObject {
@public
    __unsafe_unretained NSURLSessionTask *_task; /* the task owns the core */
    NSURLSessionTask *_selfRetain;               /* keeps the task alive while it runs */
    MBXURLSession *_session;
    MBXTaskKind _kind;
    NSUInteger _ident;
    NSURLRequest *_original, *_current;
    NSURLResponse *_response;
    NSError *_error;
    NSString *_taskDescription;
    volatile NSInteger _state;
    float _priority;
    int64_t _received, _sent, _expectedSend, _expectedReceive;
    NSData *_body;
    NSURL *_bodyFile;
    MBXDataCompletion _dataCH;
    MBXDownloadCompletion _downloadCH;
    volatile int _cancelled, _started;
    /* per-transfer state (curl thread only) */
    NSMutableData *_accum;
    NSMutableDictionary *_hdrs;
    NSString *_lastHeaderName;
    NSInteger _status;
    BOOL _responseDelivered, _redirectPending, _abortForDisposition;
    NSHTTPURLResponse *_redirectResponse;
    NSMutableData *_redirectBody;
    FILE *_file;
    NSString *_filePath;
    int64_t _lastReportedSent;
}
@end

#define MBX_TASK_INTERFACE(Name, Super) \
    @interface Name : Super { @public MBXTaskCore *_c; } @end

MBX_TASK_INTERFACE(MBXDataTask, NSURLSessionDataTask)
MBX_TASK_INTERFACE(MBXUploadTask, NSURLSessionUploadTask)
MBX_TASK_INTERFACE(MBXDownloadTask, NSURLSessionDownloadTask)

static MBXTaskCore *core_of(NSURLSessionTask *t) {
    if ([t isKindOfClass:[MBXDataTask class]]) return ((MBXDataTask *)t)->_c;
    if ([t isKindOfClass:[MBXUploadTask class]]) return ((MBXUploadTask *)t)->_c;
    if ([t isKindOfClass:[MBXDownloadTask class]]) return ((MBXDownloadTask *)t)->_c;
    return nil;
}

/* ------------------------------------------------------------------------------------------ */
#pragma mark Transfer (runs on the transfer queue)

static dispatch_queue_t transfer_queue(void) {
    static dispatch_queue_t q;
    static dispatch_once_t once;
    dispatch_once(&once, ^{ q = dispatch_queue_create("dev.macbox.compat2.urlsession.transfer", DISPATCH_QUEUE_CONCURRENT); });
    return q;
}

static NSString *mbx_user_agent(void) {
    static NSString *ua;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        NSDictionary *info = [NSBundle mainBundle].infoDictionary;
        NSString *name = info[@"CFBundleName"] ?: info[@"CFBundleExecutable"] ?: [NSProcessInfo processInfo].processName ?: @"app";
        NSString *ver = info[@"CFBundleVersion"];
        ua = [NSString stringWithFormat:@"%@%@ CFNetwork/macbox-compat2 Darwin", name, ver ? [@"/" stringByAppendingString:ver] : @" (unknown version)"];
    });
    return ua;
}

@implementation MBXTaskCore

- (id<NSObject>)delegate { return _session->_del; }
- (BOOL)usesCompletionHandler { return _dataCH != nil || _downloadCH != nil; }

- (BOOL)mbx_headersComplete {
    NSURL *url = _current.URL;
    MBXHTTPURLResponse *resp = [[MBXHTTPURLResponse alloc] mbx_initWithURL:url status:_status headers:_hdrs];
    NSString *loc = mbx_header(_hdrs, @"Location");
    BOOL isRedirect = (_status == 301 || _status == 302 || _status == 303 || _status == 307 || _status == 308) && loc.length;
    if (isRedirect) {
        _redirectPending = YES;
        _redirectResponse = resp;
        _redirectBody = [NSMutableData data];
        return YES;
    }
    return [self mbx_deliverResponse:resp];
}

- (BOOL)mbx_deliverResponse:(NSURLResponse *)resp {
    _response = resp;
    _responseDelivered = YES;
    _expectedReceive = resp.expectedContentLength >= 0 ? resp.expectedContentLength : -1;
    id del = self.delegate;
    NSURLSessionTask *task = _task;
    if (_kind != MBXKindDownload && !self.usesCompletionHandler &&
        [del respondsToSelector:@selector(URLSession:dataTask:didReceiveResponse:completionHandler:)]) {
        __block NSURLSessionResponseDisposition disp = NSURLSessionResponseAllow;
        dispatch_semaphore_t sem = dispatch_semaphore_create(0);
        MBXURLSession *s = _session;
        [s mbx_deliver:^{
            [(id<NSURLSessionDataDelegate>)del URLSession:s dataTask:(NSURLSessionDataTask *)task didReceiveResponse:resp
                                         completionHandler:^(NSURLSessionResponseDisposition d) {
                                             disp = d;
                                             dispatch_semaphore_signal(sem);
                                         }];
        }];
        dispatch_semaphore_wait(sem, DISPATCH_TIME_FOREVER);
        if (disp == NSURLSessionResponseCancel) {
            _cancelled = 1;
            _abortForDisposition = YES;
            return NO;
        }
        /* BecomeDownload / BecomeStream are not supported: treated as Allow. */
    }
    if (_kind == MBXKindDownload) {
        char tmpl[1024];
        snprintf(tmpl, sizeof tmpl, "%s", [NSTemporaryDirectory() stringByAppendingPathComponent:@"CFNetworkDownload_XXXXXX"].fileSystemRepresentation);
        int fd = mkstemp(tmpl);
        if (fd < 0) return NO;
        _filePath = [NSString stringWithUTF8String:tmpl];
        NSString *withExt = [_filePath stringByAppendingPathExtension:@"tmp"];
        if (rename(tmpl, withExt.fileSystemRepresentation) == 0) _filePath = withExt;
        _file = fdopen(fd, "wb");
        if (!_file) { close(fd); return NO; }
    }
    return YES;
}

static size_t mbx_header_cb(char *buf, size_t size, size_t nitems, void *ud) {
    MBXTaskCore *c = (__bridge MBXTaskCore *)ud;
    size_t len = size * nitems;
    if (c->_cancelled) return 0;
    @autoreleasepool {
        NSString *line = [[NSString alloc] initWithBytes:buf length:len encoding:NSUTF8StringEncoding]
                             ?: [[NSString alloc] initWithBytes:buf length:len encoding:NSISOLatin1StringEncoding];
        BOOL continuation = line.length && ([line characterAtIndex:0] == ' ' || [line characterAtIndex:0] == '\t');
        line = [line stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
        if ([line hasPrefix:@"HTTP/"]) {
            NSArray *parts = [line componentsSeparatedByString:@" "];
            c->_status = parts.count > 1 ? [parts[1] integerValue] : 0;
            c->_hdrs = [NSMutableDictionary dictionary];
            c->_lastHeaderName = nil;
            return len;
        }
        if (line.length == 0) {
            if (c->_status >= 100 && c->_status < 200) return len; /* interim response */
            if (c->_responseDelivered || c->_redirectPending) return len;
            return [c mbx_headersComplete] ? len : 0;
        }
        if (continuation && c->_lastHeaderName) {
            c->_hdrs[c->_lastHeaderName] = [NSString stringWithFormat:@"%@ %@", c->_hdrs[c->_lastHeaderName], line];
            return len;
        }
        NSRange colon = [line rangeOfString:@":"];
        if (colon.location == NSNotFound) return len;
        NSString *name = mbx_canonical_header_name([[line substringToIndex:colon.location] stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet]);
        NSString *value = [[line substringFromIndex:colon.location + 1] stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet];
        NSString *existingKey = nil;
        for (NSString *k in c->_hdrs) if ([k caseInsensitiveCompare:name] == NSOrderedSame) { existingKey = k; break; }
        if (existingKey) c->_hdrs[existingKey] = [NSString stringWithFormat:@"%@, %@", c->_hdrs[existingKey], value];
        else c->_hdrs[name] = value;
        c->_lastHeaderName = existingKey ?: name;
    }
    return len;
}

static size_t mbx_write_cb(char *ptr, size_t size, size_t nmemb, void *ud) {
    MBXTaskCore *c = (__bridge MBXTaskCore *)ud;
    size_t len = size * nmemb;
    if (c->_cancelled) return 0;
    if (c->_redirectPending) { [c->_redirectBody appendBytes:ptr length:len]; return len; }
    if (!c->_responseDelivered) {
        if (!c->_hdrs) c->_hdrs = [NSMutableDictionary dictionary];
        if (![c mbx_headersComplete]) return 0;
        if (c->_redirectPending) { [c->_redirectBody appendBytes:ptr length:len]; return len; }
    }
    c->_received += len;
    @autoreleasepool {
        if (c->_kind == MBXKindDownload) {
            if (!c->_file || fwrite(ptr, 1, len, c->_file) != len) return 0;
            id del = c.delegate;
            if (!c.usesCompletionHandler && [del respondsToSelector:@selector(URLSession:downloadTask:didWriteData:totalBytesWritten:totalBytesExpectedToWrite:)]) {
                int64_t total = c->_received, exp = c->_expectedReceive;
                NSURLSessionTask *task = c->_task;
                MBXURLSession *s = c->_session;
                [s mbx_deliver:^{
                    [(id<NSURLSessionDownloadDelegate>)del URLSession:s downloadTask:(NSURLSessionDownloadTask *)task
                                                         didWriteData:(int64_t)len totalBytesWritten:total totalBytesExpectedToWrite:exp];
                }];
            }
        } else {
            id del = c.delegate;
            if (!c.usesCompletionHandler && [del respondsToSelector:@selector(URLSession:dataTask:didReceiveData:)]) {
                NSData *chunk = [NSData dataWithBytes:ptr length:len];
                NSURLSessionTask *task = c->_task;
                MBXURLSession *s = c->_session;
                [s mbx_deliver:^{
                    [(id<NSURLSessionDataDelegate>)del URLSession:s dataTask:(NSURLSessionDataTask *)task didReceiveData:chunk];
                }];
            } else {
                [c->_accum appendBytes:ptr length:len];
            }
        }
    }
    return len;
}

static int mbx_xferinfo_cb(void *ud, curl_off_t dltotal, curl_off_t dlnow, curl_off_t ultotal, curl_off_t ulnow) {
    MBXTaskCore *c = (__bridge MBXTaskCore *)ud;
    if (c->_cancelled) return 1;
    if (ulnow > c->_lastReportedSent) {
        int64_t delta = ulnow - c->_lastReportedSent;
        c->_lastReportedSent = ulnow;
        c->_sent = ulnow;
        id del = c.delegate;
        if ([del respondsToSelector:@selector(URLSession:task:didSendBodyData:totalBytesSent:totalBytesExpectedToSend:)]) {
            int64_t total = ulnow, exp = c->_expectedSend;
            NSURLSessionTask *task = c->_task;
            MBXURLSession *s = c->_session;
            [s mbx_deliver:^{
                [(id<NSURLSessionTaskDelegate>)del URLSession:s task:task didSendBodyData:delta totalBytesSent:total totalBytesExpectedToSend:exp];
            }];
        }
    }
    return 0;
}

/* Request body for this hop: upload data/file override the request's own body. */
- (NSData *)mbx_bodyForRequest:(NSURLRequest *)req {
    if (_body) return _body;
    if (_bodyFile) return [NSData dataWithContentsOfURL:_bodyFile options:NSDataReadingMappedIfSafe error:nil];
    if (req.HTTPBody) return req.HTTPBody;
    id st = req.HTTPBodyStream;
    if (st) {
        NSMutableData *d = [NSMutableData data];
        uint8_t buf[16384];
        [st open];
        NSInteger n;
        while ((n = [st read:buf maxLength:sizeof buf]) > 0) [d appendBytes:buf length:(NSUInteger)n];
        [st close];
        return d;
    }
    return nil;
}

/* One HTTP exchange with curl. Returns the curl result code. */
- (CURLcode)mbx_performRequest:(NSURLRequest *)req errorText:(NSString **)errText {
    CURL *h = C.easy_init();
    if (!h) return MBX_CURLE_FILE_COULDNT_READ_FILE;
    char errbuf[256] = {0};
    struct curl_slist *hl = NULL;
    NSURLSessionConfiguration *cfg = _session->_cfg;
    NSString *urlString = req.URL.absoluteString;
    C.easy_setopt(h, MBX_CURLOPT_URL, urlString.UTF8String);
    C.easy_setopt(h, MBX_CURLOPT_NOSIGNAL, 1L);
    C.easy_setopt(h, MBX_CURLOPT_ERRORBUFFER, errbuf);
    C.easy_setopt(h, MBX_CURLOPT_PROTOCOLS, (long)(MBX_CURLPROTO_HTTP | MBX_CURLPROTO_HTTPS));
    C.easy_setopt(h, MBX_CURLOPT_FOLLOWLOCATION, 0L);
    C.easy_setopt(h, MBX_CURLOPT_HEADERFUNCTION, (mbx_curl_data_cb)mbx_header_cb);
    C.easy_setopt(h, MBX_CURLOPT_HEADERDATA, (__bridge void *)self);
    C.easy_setopt(h, MBX_CURLOPT_WRITEFUNCTION, (mbx_curl_data_cb)mbx_write_cb);
    C.easy_setopt(h, MBX_CURLOPT_WRITEDATA, (__bridge void *)self);
    C.easy_setopt(h, MBX_CURLOPT_NOPROGRESS, 0L);
    C.easy_setopt(h, MBX_CURLOPT_XFERINFOFUNCTION, (mbx_curl_xferinfo_cb)mbx_xferinfo_cb);
    C.easy_setopt(h, MBX_CURLOPT_XFERINFODATA, (__bridge void *)self);
    C.easy_setopt(h, MBX_CURLOPT_ACCEPT_ENCODING, ""); /* every encoding curl can decode */
    const char *ca = mbx_ca_bundle();
    if (ca) C.easy_setopt(h, MBX_CURLOPT_CAINFO, ca);

    /* timeouts: idle (request) and total (resource) */
    NSTimeInterval idle = req.timeoutInterval > 0 ? req.timeoutInterval : 60;
    if (cfg.timeoutIntervalForRequest > 0 && cfg.timeoutIntervalForRequest < idle) idle = cfg.timeoutIntervalForRequest;
    C.easy_setopt(h, MBX_CURLOPT_CONNECTTIMEOUT_MS, (long)(idle * 1000));
    C.easy_setopt(h, MBX_CURLOPT_LOW_SPEED_LIMIT, 1L);
    C.easy_setopt(h, MBX_CURLOPT_LOW_SPEED_TIME, (long)(idle < 1 ? 1 : idle + 0.5));
    if (cfg.timeoutIntervalForResource > 0) C.easy_setopt(h, MBX_CURLOPT_TIMEOUT_MS, (long)(cfg.timeoutIntervalForResource * 1000));

    /* cookies: one curl share per session */
    BOOL cookies = cfg.HTTPShouldSetCookies && req.HTTPShouldHandleCookies && _session->_share;
    if (cookies) {
        C.easy_setopt(h, MBX_CURLOPT_SHARE, _session->_share);
        C.easy_setopt(h, MBX_CURLOPT_COOKIEFILE, "");
    }

    /* headers: configuration first, the request's own win */
    NSMutableDictionary *headers = [NSMutableDictionary dictionary];
    void (^merge)(NSDictionary *) = ^(NSDictionary *d) {
        for (NSString *k in d) {
            for (NSString *e in headers.allKeys) if ([e caseInsensitiveCompare:k] == NSOrderedSame) [headers removeObjectForKey:e];
            id v = d[k];
            headers[k] = [v isKindOfClass:[NSString class]] ? v : [v description];
        }
    };
    merge(cfg.HTTPAdditionalHeaders);
    merge(req.allHTTPHeaderFields);
    if (!mbx_header(headers, @"User-Agent")) headers[@"User-Agent"] = mbx_user_agent();
    if (!mbx_header(headers, @"Accept-Language")) headers[@"Accept-Language"] = @"en-US,en;q=0.9";
    for (NSString *k in headers) {
        NSString *line = [headers[k] length] ? [NSString stringWithFormat:@"%@: %@", k, headers[k]] : [NSString stringWithFormat:@"%@;", k];
        hl = C.slist_append(hl, line.UTF8String);
    }
    hl = C.slist_append(hl, "Expect:"); /* no 100-continue round trip */
    C.easy_setopt(h, MBX_CURLOPT_HTTPHEADER, hl);

    /* method and body */
    NSString *method = req.HTTPMethod.length ? req.HTTPMethod.uppercaseString : @"GET";
    NSData *body = [self mbx_bodyForRequest:req];
    if ([method isEqualToString:@"HEAD"]) {
        C.easy_setopt(h, MBX_CURLOPT_NOBODY, 1L);
    } else if (body) {
        _expectedSend = (int64_t)body.length;
        C.easy_setopt(h, MBX_CURLOPT_POSTFIELDSIZE_LARGE, (curl_off_t)body.length);
        C.easy_setopt(h, MBX_CURLOPT_POSTFIELDS, body.length ? body.bytes : "");
        if (![method isEqualToString:@"POST"]) C.easy_setopt(h, MBX_CURLOPT_CUSTOMREQUEST, method.UTF8String);
    } else if ([method isEqualToString:@"GET"]) {
        C.easy_setopt(h, MBX_CURLOPT_HTTPGET, 1L);
    } else {
        C.easy_setopt(h, MBX_CURLOPT_CUSTOMREQUEST, method.UTF8String);
    }

    CURLcode rc = C.easy_perform(h);
    if (rc != MBX_CURLE_OK && errText) *errText = errbuf[0] ? @(errbuf) : (C.easy_strerror ? @(C.easy_strerror(rc)) : nil);
    if (rc == MBX_CURLE_OK && !_responseDelivered && !_redirectPending) {
        /* bodiless reply whose header block we did not see end (should not happen) */
        if (!_hdrs) _hdrs = [NSMutableDictionary dictionary];
        long code = 0;
        C.easy_getinfo(h, MBX_CURLINFO_RESPONSE_CODE, &code);
        if (!_status) _status = code;
        if (![self mbx_headersComplete]) rc = MBX_CURLE_ABORTED_BY_CALLBACK;
    }
    (void)body; /* body must stay alive until easy_perform returns */
    C.slist_free_all(hl);
    C.easy_cleanup(h);
    return rc;
}

- (void)mbx_resetHop {
    _hdrs = nil; _lastHeaderName = nil; _status = 0;
    _responseDelivered = NO; _redirectPending = NO; _redirectResponse = nil; _redirectBody = nil;
    _received = 0; _lastReportedSent = 0;
}

/* Builds the follow-up request for a redirect, per RFC 9110 and macOS behaviour (POST becomes GET
 * on 301/302/303). */
- (NSURLRequest *)mbx_redirectRequestFrom:(NSURLRequest *)req response:(NSHTTPURLResponse *)resp {
    NSString *loc = mbx_header(resp.allHeaderFields, @"Location");
    NSURL *target = [NSURL URLWithString:loc relativeToURL:req.URL].absoluteURL;
    if (!target) return nil;
    /* built from scratch: Darling's -setValue:nil forHTTPHeaderField: and -setHTTPBody:nil crash */
    NSInteger st = resp.statusCode;
    NSString *m = req.HTTPMethod.uppercaseString ?: @"GET";
    BOOL toGet = st == 303 ? ![m isEqualToString:@"HEAD"] : ((st == 301 || st == 302) && [m isEqualToString:@"POST"]);
    NSMutableURLRequest *n = [NSMutableURLRequest requestWithURL:target cachePolicy:req.cachePolicy timeoutInterval:req.timeoutInterval];
    n.HTTPMethod = toGet ? @"GET" : m;
    NSMutableDictionary *h = [NSMutableDictionary dictionary];
    [req.allHTTPHeaderFields enumerateKeysAndObjectsUsingBlock:^(NSString *k, NSString *v, BOOL *stop) {
        if (toGet && ([k caseInsensitiveCompare:@"Content-Type"] == NSOrderedSame || [k caseInsensitiveCompare:@"Content-Length"] == NSOrderedSame)) return;
        h[k] = v;
    }];
    if (h.count) n.allHTTPHeaderFields = h;
    if (!toGet) {
        if (req.HTTPBody) n.HTTPBody = req.HTTPBody;
        else if (req.HTTPBodyStream) n.HTTPBodyStream = req.HTTPBodyStream;
    }
    n.HTTPShouldHandleCookies = req.HTTPShouldHandleCookies;
    return n;
}

- (void)mbx_runFile {
    NSURL *url = _current.URL;
    NSData *d = [NSData dataWithContentsOfURL:url options:0 error:nil];
    if (!d) { [self mbx_finish:mbx_url_error(NSURLErrorFileDoesNotExist, url, nil)]; return; }
    MBXURLResponse *r = [[MBXURLResponse alloc] mbx_initWithURL:url mime:mbx_mime_for_extension(url.pathExtension) length:(long long)d.length];
    if (![self mbx_deliverResponse:r]) { [self mbx_finish:mbx_url_error(NSURLErrorCancelled, url, nil)]; return; }
    if (_kind == MBXKindDownload) {
        fwrite(d.bytes, 1, d.length, _file);
        _received = (int64_t)d.length;
    } else {
        mbx_write_cb((char *)d.bytes, 1, d.length, (__bridge void *)self);
    }
    [self mbx_finish:nil];
}

- (void)mbx_run {
    @autoreleasepool {
        _accum = [NSMutableData data];
        NSURL *url = _current.URL;
        NSString *scheme = url.scheme.lowercaseString;
        if (_cancelled) { [self mbx_finish:mbx_url_error(NSURLErrorCancelled, url, nil)]; return; }
        if ([scheme isEqualToString:@"file"]) { [self mbx_runFile]; return; }
        if (!([scheme isEqualToString:@"http"] || [scheme isEqualToString:@"https"]) || !url.host.length) {
            [self mbx_finish:mbx_url_error(scheme.length ? NSURLErrorUnsupportedURL : NSURLErrorBadURL, url, nil)];
            return;
        }
        if (!mbx_curl_load()) {
            [self mbx_finish:mbx_url_error(NSURLErrorCannotLoadFromNetwork, url, @"libcurl is not available")];
            return;
        }
        NSURLRequest *req = _current;
        for (int hops = 0;; hops++) {
            [self mbx_resetHop];
            NSString *errText = nil;
            CURLcode rc = [self mbx_performRequest:req errorText:&errText];
            if (_cancelled) { [self mbx_finish:mbx_url_error(NSURLErrorCancelled, req.URL, nil)]; return; }
            if (rc != MBX_CURLE_OK) {
                MBX_LOG("curl error %d (%s) for %s", rc, errText.UTF8String ?: "", req.URL.absoluteString.UTF8String);
                [self mbx_finish:mbx_url_error(mbx_map_curl(rc), req.URL, errText)];
                return;
            }
            if (!_redirectPending) break;
            NSHTTPURLResponse *rr = _redirectResponse;
            NSData *rbody = _redirectBody;
            if (hops >= 16) { [self mbx_finish:mbx_url_error(NSURLErrorHTTPTooManyRedirects, req.URL, nil)]; return; }
            NSURLRequest *next = [self mbx_redirectRequestFrom:req response:rr];
            id del = self.delegate;
            if (next && [del respondsToSelector:@selector(URLSession:task:willPerformHTTPRedirection:newRequest:completionHandler:)]) {
                __block NSURLRequest *chosen = nil;
                dispatch_semaphore_t sem = dispatch_semaphore_create(0);
                MBXURLSession *s = _session;
                NSURLSessionTask *task = _task;
                NSURLRequest *proposed = next;
                [s mbx_deliver:^{
                    [(id<NSURLSessionTaskDelegate>)del URLSession:s task:task willPerformHTTPRedirection:rr newRequest:proposed
                                                completionHandler:^(NSURLRequest *r) {
                                                    chosen = r;
                                                    dispatch_semaphore_signal(sem);
                                                }];
                }];
                dispatch_semaphore_wait(sem, DISPATCH_TIME_FOREVER);
                next = chosen;
            }
            if (!next) {
                /* redirect refused: the 3xx response is the final response */
                _redirectPending = NO;
                if (![self mbx_deliverResponse:rr]) { [self mbx_finish:mbx_url_error(NSURLErrorCancelled, req.URL, nil)]; return; }
                if (rbody.length) mbx_write_cb((char *)rbody.bytes, 1, rbody.length, (__bridge void *)self);
                break;
            }
            req = next;
            _current = next;
        }
        [self mbx_finish:nil];
    }
}

- (void)mbx_finish:(NSError *)err {
    if (_file) { fclose(_file); _file = NULL; }
    if (_abortForDisposition) err = mbx_url_error(NSURLErrorCancelled, _current.URL, nil);
    _error = err;
    _state = NSURLSessionTaskStateCompleted;
    MBXURLSession *s = _session;
    NSURLSessionTask *task = _task;
    id del = self.delegate;
    NSData *data = err ? nil : [_accum copy];
    NSURLResponse *resp = _response;
    NSString *path = _filePath;
    NSURL *location = (path && !err) ? [NSURL fileURLWithPath:path] : nil;
    MBXDataCompletion dch = _dataCH;
    MBXDownloadCompletion dlch = _downloadCH;
    _dataCH = nil; _downloadCH = nil;
    [s mbx_deliver:^{
        if (dch) {
            dch(data, resp, err);
        } else if (dlch) {
            dlch(location, resp, err);
        } else {
            if (location && [del respondsToSelector:@selector(URLSession:downloadTask:didFinishDownloadingToURL:)])
                [(id<NSURLSessionDownloadDelegate>)del URLSession:s downloadTask:(NSURLSessionDownloadTask *)task didFinishDownloadingToURL:location];
        }
        if (!dch && !dlch && [del respondsToSelector:@selector(URLSession:task:didCompleteWithError:)])
            [(id<NSURLSessionTaskDelegate>)del URLSession:s task:task didCompleteWithError:err];
        if (path) [[NSFileManager defaultManager] removeItemAtPath:path error:nil];
        [s mbx_taskFinished:task];
    }];
    _accum = nil;
}

- (void)mbx_resume {
    if (_state == NSURLSessionTaskStateCompleted || _state == NSURLSessionTaskStateCanceling) return;
    _state = NSURLSessionTaskStateRunning;
    if (__sync_lock_test_and_set(&_started, 1)) return; /* suspend after start is not supported: keeps running */
    _selfRetain = _task;
    dispatch_async(transfer_queue(), ^{ [self mbx_run]; });
}

- (void)mbx_cancel {
    if (_state == NSURLSessionTaskStateCompleted) return;
    _cancelled = 1;
    _state = NSURLSessionTaskStateCanceling;
    if (!__sync_lock_test_and_set(&_started, 1)) {
        _selfRetain = _task;
        dispatch_async(transfer_queue(), ^{ [self mbx_finish:mbx_url_error(NSURLErrorCancelled, self->_current.URL, nil)]; });
    }
}
@end

/* ------------------------------------------------------------------------------------------ */
#pragma mark Task classes

#define MBX_TASK_METHODS                                                                         \
    -(NSUInteger)taskIdentifier { return _c->_ident; }                                           \
    -(NSURLRequest *)originalRequest { return _c->_original; }                                   \
    -(NSURLRequest *)currentRequest { return _c->_current; }                                     \
    -(NSURLResponse *)response { return _c->_response; }                                         \
    -(NSError *)error { return _c->_error; }                                                     \
    -(int64_t)countOfBytesReceived { return _c->_received; }                                     \
    -(int64_t)countOfBytesSent { return _c->_sent; }                                             \
    -(int64_t)countOfBytesExpectedToSend { return _c->_expectedSend; }                           \
    -(int64_t)countOfBytesExpectedToReceive { return _c->_expectedReceive; }                     \
    -(NSString *)taskDescription { return _c->_taskDescription; }                                \
    -(void)setTaskDescription:(NSString *)d { _c->_taskDescription = [d copy]; }                 \
    -(NSURLSessionTaskState)state { return (NSURLSessionTaskState)_c->_state; }                  \
    -(float)priority { return _c->_priority; }                                                   \
    -(void)setPriority:(float)p { _c->_priority = p; }                                           \
    -(void)resume { [_c mbx_resume]; }                                                           \
    -(void)suspend {                                                                             \
        if (_c->_state == NSURLSessionTaskStateRunning && !_c->_started)                        \
            _c->_state = NSURLSessionTaskStateSuspended;                                         \
    }                                                                                            \
    -(void)cancel { [_c mbx_cancel]; }                                                           \
    -(id)copyWithZone:(NSZone *)z { return self; }                                               \
    -(NSString *)description {                                                                   \
        static const char *st[] = {"running", "suspended", "canceling", "completed"};            \
        return [NSString stringWithFormat:@"<%@: %p>{ taskIdentifier: %lu } { %s }",             \
                                          NSStringFromClass([self class]), self,                  \
                                          (unsigned long)_c->_ident, st[_c->_state & 3]];         \
    }

@implementation MBXDataTask
MBX_TASK_METHODS
@end
@implementation MBXUploadTask
MBX_TASK_METHODS
@end
@implementation MBXDownloadTask
MBX_TASK_METHODS
- (void)cancelByProducingResumeData:(void (^)(NSData *))handler {
    [self cancel];
    if (handler) [_c->_session mbx_deliver:^{ handler(nil); }]; /* resuming is not supported */
}
@end

/* ------------------------------------------------------------------------------------------ */
#pragma mark Session

static void mbx_share_lock(CURL *h, int data, int access, void *ud) { pthread_mutex_lock((pthread_mutex_t *)ud); }
static void mbx_share_unlock(CURL *h, int data, void *ud) { pthread_mutex_unlock((pthread_mutex_t *)ud); }

@implementation MBXURLSession

- (instancetype)mbx_initWithConfiguration:(NSURLSessionConfiguration *)cfg delegate:(id)del queue:(NSOperationQueue *)q {
    _cfg = [cfg copy] ?: cfg_default(Nil, NULL);
    _del = del;
    if (q) _dq = q;
    else {
        _dq = [[NSOperationQueue alloc] init];
        _dq.maxConcurrentOperationCount = 1;
        _dq.name = @"NSURLSession delegate queue";
    }
    _tasks = [NSMutableArray array];
    _nextID = 1;
    pthread_mutex_init(&_shareLock, NULL);
    if (mbx_curl_load() && C.share_init && C.share_setopt) {
        _share = C.share_init();
        if (_share) {
            C.share_setopt(_share, MBX_CURLSHOPT_LOCKFUNC, (mbx_curl_lock_cb)mbx_share_lock);
            C.share_setopt(_share, MBX_CURLSHOPT_UNLOCKFUNC, (mbx_curl_unlock_cb)mbx_share_unlock);
            C.share_setopt(_share, 5 /* CURLSHOPT_USERDATA */, &_shareLock);
            C.share_setopt(_share, MBX_CURLSHOPT_SHARE, (long)MBX_CURL_LOCK_DATA_COOKIE);
        }
    }
    return self;
}

- (void)dealloc {
    if (_share && C.share_cleanup) C.share_cleanup(_share);
    pthread_mutex_destroy(&_shareLock);
}

- (NSURLSessionConfiguration *)configuration { return [_cfg copy]; }
- (id)delegate { return _del; }
- (NSOperationQueue *)delegateQueue { return _dq; }
- (NSString *)sessionDescription { return _desc; }
- (void)setSessionDescription:(NSString *)d { _desc = [d copy]; }

- (void)mbx_deliver:(void (^)(void))block { [_dq addOperationWithBlock:block]; }
- (void)mbx_deliverAndWait:(void (^)(void))block {
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    [_dq addOperationWithBlock:^{ block(); dispatch_semaphore_signal(sem); }];
    dispatch_semaphore_wait(sem, DISPATCH_TIME_FOREVER);
}

- (NSURLSessionTask *)mbx_taskOfKind:(MBXTaskKind)kind request:(NSURLRequest *)req body:(NSData *)body file:(NSURL *)file
                            dataCH:(MBXDataCompletion)dch downloadCH:(MBXDownloadCompletion)dlch {
    if (!req) [NSException raise:NSInvalidArgumentException format:@"Cannot create a task with a nil request"];
    MBXTaskCore *c = [MBXTaskCore new];
    NSURLSessionTask *t;
    switch (kind) {
    case MBXKindData: { MBXDataTask *x = [MBXDataTask alloc]; x->_c = c; t = x; break; }
    case MBXKindUpload: { MBXUploadTask *x = [MBXUploadTask alloc]; x->_c = c; t = x; break; }
    default: { MBXDownloadTask *x = [MBXDownloadTask alloc]; x->_c = c; t = x; break; }
    }
    c->_task = t;
    c->_session = self;
    c->_kind = kind;
    c->_original = [req copy];
    c->_current = [req copy];
    c->_body = [body copy];
    c->_bodyFile = file;
    c->_dataCH = [dch copy];
    c->_downloadCH = [dlch copy];
    c->_state = NSURLSessionTaskStateSuspended;
    c->_priority = 0.5f;
    c->_expectedReceive = 0;
    c->_expectedSend = body ? (int64_t)body.length : 0;
    @synchronized(self) {
        if (_invalidating && !_shared)
            [NSException raise:NSGenericException format:@"Task created in a session that has been invalidated"];
        c->_ident = _nextID++;
        [_tasks addObject:t];
    }
    return t;
}

- (void)mbx_taskFinished:(NSURLSessionTask *)task {
    BOOL becameInvalid = NO;
    @synchronized(self) {
        [_tasks removeObjectIdenticalTo:task];
        becameInvalid = _invalidating && !_shared && _tasks.count == 0;
    }
    MBXTaskCore *c = core_of(task);
    c->_selfRetain = nil;
    if (becameInvalid) [self mbx_becomeInvalid];
}

- (void)mbx_becomeInvalid {
    id del = _del;
    if ([del respondsToSelector:@selector(URLSession:didBecomeInvalidWithError:)])
        [(id<NSURLSessionDelegate>)del URLSession:self didBecomeInvalidWithError:nil];
    _del = nil; /* the session releases its delegate when it becomes invalid */
}

- (void)finishTasksAndInvalidate {
    if (_shared) return;
    BOOL now;
    @synchronized(self) {
        if (_invalidating) return;
        _invalidating = YES;
        now = _tasks.count == 0;
    }
    if (now) [self mbx_deliver:^{ [self mbx_becomeInvalid]; }];
}

- (void)invalidateAndCancel {
    if (_shared) return;
    NSArray *tasks;
    @synchronized(self) { tasks = [_tasks copy]; }
    [self finishTasksAndInvalidate];
    for (NSURLSessionTask *t in tasks) [t cancel];
}

- (void)resetWithCompletionHandler:(void (^)(void))h { if (h) [self mbx_deliver:h]; }
- (void)flushWithCompletionHandler:(void (^)(void))h { if (h) [self mbx_deliver:h]; }

- (NSArray *)mbx_runningTasks {
    @synchronized(self) {
        NSMutableArray *a = [NSMutableArray array];
        for (NSURLSessionTask *t in _tasks)
            if (t.state == NSURLSessionTaskStateRunning || t.state == NSURLSessionTaskStateSuspended) [a addObject:t];
        return a;
    }
}
- (void)getTasksWithCompletionHandler:(void (^)(NSArray<NSURLSessionDataTask *> *, NSArray<NSURLSessionUploadTask *> *, NSArray<NSURLSessionDownloadTask *> *))h {
    NSArray *all = [self mbx_runningTasks];
    NSMutableArray *d = [NSMutableArray array], *u = [NSMutableArray array], *dl = [NSMutableArray array];
    for (id t in all) {
        if ([t isKindOfClass:[MBXUploadTask class]]) [u addObject:t];
        else if ([t isKindOfClass:[MBXDownloadTask class]]) [dl addObject:t];
        else [d addObject:t];
    }
    if (h) [self mbx_deliver:^{ h(d, u, dl); }];
}
- (void)getAllTasksWithCompletionHandler:(void (^)(NSArray<__kindof NSURLSessionTask *> *))h {
    NSArray *all = [self mbx_runningTasks];
    if (h) [self mbx_deliver:^{ h(all); }];
}

static NSURLRequest *req_for(NSURL *url) { return url ? [NSURLRequest requestWithURL:url] : nil; }

- (NSURLSessionDataTask *)dataTaskWithRequest:(NSURLRequest *)r {
    return (id)[self mbx_taskOfKind:MBXKindData request:r body:nil file:nil dataCH:nil downloadCH:nil];
}
- (NSURLSessionDataTask *)dataTaskWithURL:(NSURL *)u { return [self dataTaskWithRequest:req_for(u)]; }
- (NSURLSessionDataTask *)dataTaskWithRequest:(NSURLRequest *)r completionHandler:(MBXDataCompletion)h {
    return (id)[self mbx_taskOfKind:MBXKindData request:r body:nil file:nil dataCH:h downloadCH:nil];
}
- (NSURLSessionDataTask *)dataTaskWithURL:(NSURL *)u completionHandler:(MBXDataCompletion)h {
    return [self dataTaskWithRequest:req_for(u) completionHandler:h];
}
- (NSURLSessionUploadTask *)uploadTaskWithRequest:(NSURLRequest *)r fromFile:(NSURL *)f {
    return (id)[self mbx_taskOfKind:MBXKindUpload request:r body:nil file:f dataCH:nil downloadCH:nil];
}
- (NSURLSessionUploadTask *)uploadTaskWithRequest:(NSURLRequest *)r fromData:(NSData *)d {
    return (id)[self mbx_taskOfKind:MBXKindUpload request:r body:d ?: [NSData data] file:nil dataCH:nil downloadCH:nil];
}
- (NSURLSessionUploadTask *)uploadTaskWithStreamedRequest:(NSURLRequest *)r {
    return (id)[self mbx_taskOfKind:MBXKindUpload request:r body:nil file:nil dataCH:nil downloadCH:nil];
}
- (NSURLSessionUploadTask *)uploadTaskWithRequest:(NSURLRequest *)r fromFile:(NSURL *)f completionHandler:(MBXDataCompletion)h {
    return (id)[self mbx_taskOfKind:MBXKindUpload request:r body:nil file:f dataCH:h downloadCH:nil];
}
- (NSURLSessionUploadTask *)uploadTaskWithRequest:(NSURLRequest *)r fromData:(NSData *)d completionHandler:(MBXDataCompletion)h {
    return (id)[self mbx_taskOfKind:MBXKindUpload request:r body:d ?: [NSData data] file:nil dataCH:h downloadCH:nil];
}
- (NSURLSessionDownloadTask *)downloadTaskWithRequest:(NSURLRequest *)r {
    return (id)[self mbx_taskOfKind:MBXKindDownload request:r body:nil file:nil dataCH:nil downloadCH:nil];
}
- (NSURLSessionDownloadTask *)downloadTaskWithURL:(NSURL *)u { return [self downloadTaskWithRequest:req_for(u)]; }
- (NSURLSessionDownloadTask *)downloadTaskWithRequest:(NSURLRequest *)r completionHandler:(MBXDownloadCompletion)h {
    return (id)[self mbx_taskOfKind:MBXKindDownload request:r body:nil file:nil dataCH:nil downloadCH:h];
}
- (NSURLSessionDownloadTask *)downloadTaskWithURL:(NSURL *)u completionHandler:(MBXDownloadCompletion)h {
    return [self downloadTaskWithRequest:req_for(u) completionHandler:h];
}
- (NSURLSessionDownloadTask *)downloadTaskWithResumeData:(NSData *)data {
    /* Resume data is not produced by compat2; such a task fails with NSURLErrorCannotLoadFromNetwork-like error. */
    return (id)[self mbx_taskOfKind:MBXKindDownload request:[NSURLRequest requestWithURL:[NSURL URLWithString:@"about:resume"]]
                               body:nil file:nil dataCH:nil downloadCH:nil];
}
- (NSString *)description { return [NSString stringWithFormat:@"<__NSURLSessionLocal: %p>", self]; }
@end

/* ------------------------------------------------------------------------------------------ */
#pragma mark Factory methods installed on Darling's classes

static id sess_shared(Class self, SEL _cmd) {
    static MBXURLSession *shared;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        shared = [[MBXURLSession alloc] mbx_initWithConfiguration:cfg_default(Nil, NULL) delegate:nil queue:nil];
        shared->_shared = YES;
    });
    return shared;
}
static id sess_with_cfg(Class self, SEL _cmd, NSURLSessionConfiguration *cfg) {
    return [[MBXURLSession alloc] mbx_initWithConfiguration:cfg delegate:nil queue:nil];
}
static id sess_with_cfg_del(Class self, SEL _cmd, NSURLSessionConfiguration *cfg, id del, NSOperationQueue *q) {
    return [[MBXURLSession alloc] mbx_initWithConfiguration:cfg delegate:del queue:q];
}

/* -[NSHTTPURLResponse valueForHTTPHeaderField:] for responses that apps build themselves. */
static id resp_value_for_header(NSHTTPURLResponse *self, SEL _cmd, NSString *field) {
    return mbx_header(self.allHeaderFields, field);
}

/* Probe: does Darling already have a working NSURLSession? */
static BOOL darling_urlsession_works(void) {
    Class s = objc_getClass("NSURLSession");
    if (!s) return NO;
    if (!class_respondsToSelector(object_getClass((id)s), @selector(sessionWithConfiguration:))) return NO;
    if (!class_respondsToSelector(objc_getClass("NSURLSessionTask"), @selector(resume))) return NO;
    @try {
        id cfg = [objc_getClass("NSURLSessionConfiguration") performSelector:@selector(defaultSessionConfiguration)];
        return cfg != nil;
    } @catch (id e) {
        return NO;
    }
}

void mbx_install_urlsession(void) {
    Class sess = objc_getClass("NSURLSession"), cfg = objc_getClass("NSURLSessionConfiguration");
    if (!sess || !cfg) { MBX_LOG("NSURLSession classes missing; urlsession not installed"); return; }
    if (!getenv("MACBOX_COMPAT2_FORCE") && darling_urlsession_works()) {
        MBX_LOG("Darling's NSURLSession works; urlsession not installed");
        return;
    }
    mbx_replace(cfg, YES, @selector(defaultSessionConfiguration), (IMP)cfg_default, "@@:");
    mbx_replace(cfg, YES, @selector(ephemeralSessionConfiguration), (IMP)cfg_ephemeral, "@@:");
    mbx_replace(cfg, YES, @selector(backgroundSessionConfigurationWithIdentifier:), (IMP)cfg_background, "@@:@");
    mbx_replace(cfg, YES, @selector(backgroundSessionConfiguration:), (IMP)cfg_background, "@@:@");
    mbx_replace(sess, YES, @selector(sharedSession), (IMP)sess_shared, "@@:");
    mbx_replace(sess, YES, @selector(sessionWithConfiguration:), (IMP)sess_with_cfg, "@@:@");
    mbx_replace(sess, YES, @selector(sessionWithConfiguration:delegate:delegateQueue:), (IMP)sess_with_cfg_del, "@@:@@@");
    Class resp = objc_getClass("NSHTTPURLResponse");
    if (resp && !class_getInstanceMethod(resp, @selector(valueForHTTPHeaderField:)))
        mbx_replace(resp, NO, @selector(valueForHTTPHeaderField:), (IMP)resp_value_for_header, "@@:@");
}
