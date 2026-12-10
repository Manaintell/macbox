// urlsession_test.m - NSURLSession behaviour test for macbox compat2.
// The same source is built natively on macOS (Apple SDK, real NSURLSession: produces the expected
// output) and with runtime/scripts/mac-cc for Darling (compat2's NSURLSession).
// Needs tests/httpserver.py on 127.0.0.1:<port>. Usage: urlsession_test [port] [--https]
// Prints one line per observation; compare whole outputs. Ends with "RESULT PASS|FAIL n".
// SPDX-License-Identifier: MIT OR Apache-2.0
#import <Foundation/Foundation.h>
#if !__has_include(<Foundation/NSURLSession.h>)
#import "MacboxCompat2.h" /* clean-room SDK: declarations for compat2's API */
#define FAILING_URL_KEY MBX_NSURLErrorFailingURLErrorKey
#else
#define FAILING_URL_KEY NSURLErrorFailingURLErrorKey
#endif
#include <stdio.h>
#include <string.h>

static int failures = 0;
static void check(const char *name, BOOL ok) {
    printf("CHECK %-34s %s\n", name, ok ? "ok" : "FAIL");
    if (!ok) failures++;
}
static void info(NSString *s) { printf("INFO %s\n", s.UTF8String); }
static NSString *base;
static NSURL *U(NSString *path) { return [NSURL URLWithString:[base stringByAppendingString:path]]; }
static id J(NSData *d) { return d ? [NSJSONSerialization JSONObjectWithData:d options:0 error:nil] : nil; }
static BOOL waitSem(dispatch_semaphore_t s, int secs) {
    return dispatch_semaphore_wait(s, dispatch_time(DISPATCH_TIME_NOW, (int64_t)secs * NSEC_PER_SEC)) == 0;
}

typedef struct { NSData *data; NSHTTPURLResponse *resp; NSError *err; } Result;
static Result run(NSURLSession *s, NSURLRequest *req) {
    __block Result r = {nil, nil, nil};
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    NSURLSessionDataTask *t = [s dataTaskWithRequest:req completionHandler:^(NSData *d, NSURLResponse *resp, NSError *e) {
        r.data = d; r.resp = (NSHTTPURLResponse *)resp; r.err = e;
        dispatch_semaphore_signal(sem);
    }];
    [t resume];
    if (!waitSem(sem, 20)) printf("TIMEOUT %s\n", req.URL.absoluteString.UTF8String);
    return r;
}

// ---------------------------------------------------------------------------------------------
@interface Recorder : NSObject <NSURLSessionDataDelegate, NSURLSessionDownloadDelegate>
@property (strong) NSMutableArray<NSString *> *events;
@property (strong) NSMutableData *data;
@property (strong) NSError *error;
@property (strong) dispatch_semaphore_t done;
@property (strong) dispatch_semaphore_t invalid;
@property NSURLSessionResponseDisposition disposition;
@property BOOL refuseRedirect;
@property BOOL sawDownloadFile;
@property int64_t downloadedBytes;
@property int64_t sentBytes;
@end

@implementation Recorder
- (instancetype)init {
    if ((self = [super init])) {
        _events = [NSMutableArray array];
        _data = [NSMutableData data];
        _done = dispatch_semaphore_create(0);
        _invalid = dispatch_semaphore_create(0);
        _disposition = NSURLSessionResponseAllow;
    }
    return self;
}
- (void)add:(NSString *)e { @synchronized(self) { if (![self.events.lastObject isEqualToString:e]) [self.events addObject:e]; } }
- (void)URLSession:(NSURLSession *)s dataTask:(NSURLSessionDataTask *)t didReceiveResponse:(NSURLResponse *)r
    completionHandler:(void (^)(NSURLSessionResponseDisposition))ch {
    [self add:[NSString stringWithFormat:@"response:%ld", (long)((NSHTTPURLResponse *)r).statusCode]];
    ch(self.disposition);
}
- (void)URLSession:(NSURLSession *)s dataTask:(NSURLSessionDataTask *)t didReceiveData:(NSData *)d {
    [self add:@"data"];
    [self.data appendData:d];
}
- (void)URLSession:(NSURLSession *)s task:(NSURLSessionTask *)t willPerformHTTPRedirection:(NSHTTPURLResponse *)r
    newRequest:(NSURLRequest *)req completionHandler:(void (^)(NSURLRequest *))ch {
    [self add:[NSString stringWithFormat:@"redirect:%ld->%@", (long)r.statusCode, req.URL.path]];
    ch(self.refuseRedirect ? nil : req);
}
- (void)URLSession:(NSURLSession *)s task:(NSURLSessionTask *)t didSendBodyData:(int64_t)b totalBytesSent:(int64_t)total
    totalBytesExpectedToSend:(int64_t)exp {
    [self add:@"sent"];
    self.sentBytes = total;
}
- (void)URLSession:(NSURLSession *)s downloadTask:(NSURLSessionDownloadTask *)t didWriteData:(int64_t)w totalBytesWritten:(int64_t)total
    totalBytesExpectedToWrite:(int64_t)exp {
    [self add:@"write"];
    self.downloadedBytes = total;
}
- (void)URLSession:(NSURLSession *)s downloadTask:(NSURLSessionDownloadTask *)t didFinishDownloadingToURL:(NSURL *)loc {
    [self add:@"finished-download"];
    self.sawDownloadFile = [[NSFileManager defaultManager] fileExistsAtPath:loc.path];
    self.downloadedBytes = (int64_t)[[[NSFileManager defaultManager] attributesOfItemAtPath:loc.path error:nil] fileSize];
}
- (void)URLSession:(NSURLSession *)s task:(NSURLSessionTask *)t didCompleteWithError:(NSError *)e {
    [self add:e ? [NSString stringWithFormat:@"complete:%ld", (long)e.code] : @"complete"];
    self.error = e;
    dispatch_semaphore_signal(self.done);
}
- (void)URLSession:(NSURLSession *)s didBecomeInvalidWithError:(NSError *)e {
    [self add:@"invalid"];
    dispatch_semaphore_signal(self.invalid);
}
@end

static NSString *events(Recorder *r) { return [r.events componentsJoinedByString:@","]; }

// ---------------------------------------------------------------------------------------------
int main(int argc, const char *argv[]) {
    setvbuf(stdout, NULL, _IOLBF, 0);
    @autoreleasepool {
        int port = argc > 1 ? atoi(argv[1]) : 8766;
        BOOL https = argc > 2 && !strcmp(argv[2], "--https");
        base = [NSString stringWithFormat:@"http://127.0.0.1:%d", port];
        printf("urlsession_test\n");

        // 1. GET with a completion handler (ephemeral session)
        NSURLSessionConfiguration *cfg = [NSURLSessionConfiguration ephemeralSessionConfiguration];
        cfg.timeoutIntervalForRequest = 10;
        cfg.HTTPAdditionalHeaders = @{ @"X-Compat2" : @"config" };
        NSURLSession *s = [NSURLSession sessionWithConfiguration:cfg];
        check("config-copy", s.configuration != cfg && s.configuration.timeoutIntervalForRequest == 10);
        check("default-config-timeout", [NSURLSessionConfiguration defaultSessionConfiguration].timeoutIntervalForRequest == 60);
        Result r = run(s, [NSURLRequest requestWithURL:U(@"/api/items")]);
        check("get-no-error", r.err == nil);
        check("get-status-200", r.resp.statusCode == 200);
        check("get-is-http-response", [r.resp isKindOfClass:[NSHTTPURLResponse class]]);
        check("get-json", [J(r.data)[@"items"] count] == 3);
        info([NSString stringWithFormat:@"get MIMEType=%@ encoding=%@ length=%lld url=%@", r.resp.MIMEType,
                                        r.resp.textEncodingName, r.resp.expectedContentLength, r.resp.URL.path]);
        check("get-header-case-insensitive", [[r.resp valueForHTTPHeaderField:@"content-type"] hasPrefix:@"application/json"]);
        check("get-allHeaderFields", [r.resp.allHeaderFields[@"Content-Type"] hasPrefix:@"application/json"]);

        // 2. POST JSON body (data task) and PUT (upload task)
        NSMutableURLRequest *post = [NSMutableURLRequest requestWithURL:U(@"/api/echo")];
        post.HTTPMethod = @"POST";
        [post setValue:@"application/json" forHTTPHeaderField:@"Content-Type"];
        post.HTTPBody = [NSJSONSerialization dataWithJSONObject:@{ @"hello" : @"darling" } options:0 error:nil];
        r = run(s, post);
        NSDictionary *echo = J(r.data);
        check("post-echo", r.resp.statusCode == 200 && [echo[@"received"][@"hello"] isEqualToString:@"darling"] &&
                               [echo[@"method"] isEqualToString:@"POST"]);
        NSMutableURLRequest *put = [NSMutableURLRequest requestWithURL:U(@"/api/echo")];
        put.HTTPMethod = @"PUT";
        [put setValue:@"application/json" forHTTPHeaderField:@"Content-Type"];
        dispatch_semaphore_t sem = dispatch_semaphore_create(0);
        __block NSDictionary *putEcho = nil;
        [[s uploadTaskWithRequest:put fromData:[@"[1,2,3]" dataUsingEncoding:NSUTF8StringEncoding]
                completionHandler:^(NSData *d, NSURLResponse *resp, NSError *e) {
                    putEcho = J(d);
                    dispatch_semaphore_signal(sem);
                }] resume];
        waitSem(sem, 20);
        check("upload-put", [putEcho[@"method"] isEqualToString:@"PUT"] && [putEcho[@"received"] count] == 3);
        NSMutableURLRequest *form = [NSMutableURLRequest requestWithURL:U(@"/api/echo")];
        form.HTTPMethod = @"POST";
        form.HTTPBody = [@"a=1" dataUsingEncoding:NSUTF8StringEncoding];
        r = run(s, form);
        info([NSString stringWithFormat:@"default body content-type=%@", J(r.data)[@"contentType"]]);

        // 3. HTTP error statuses are responses, not errors
        r = run(s, [NSURLRequest requestWithURL:U(@"/status/404")]);
        check("status-404-no-error", r.err == nil && r.resp.statusCode == 404);
        check("status-404-body", [J(r.data)[@"status"] intValue] == 404);
        r = run(s, [NSURLRequest requestWithURL:U(@"/status/500")]);
        check("status-500", r.err == nil && r.resp.statusCode == 500);

        // 4. redirects are followed
        r = run(s, [NSURLRequest requestWithURL:U(@"/redirect/3")]);
        check("redirect-followed", r.resp.statusCode == 200 && [r.resp.URL.path isEqualToString:@"/redirect/0"] &&
                                       [[[NSString alloc] initWithData:r.data encoding:NSUTF8StringEncoding] isEqualToString:@"done"]);
        NSMutableURLRequest *seeOther = [NSMutableURLRequest requestWithURL:U(@"/see-other")];
        seeOther.HTTPMethod = @"POST";
        seeOther.HTTPBody = [@"x" dataUsingEncoding:NSUTF8StringEncoding];
        r = run(s, seeOther);
        check("redirect-303-becomes-get", r.resp.statusCode == 200 && [J(r.data)[@"items"] count] == 3);

        // 5. headers, gzip, chunked, attachment name
        r = run(s, [NSURLRequest requestWithURL:U(@"/headers")]);
        NSDictionary *h = J(r.data);
        check("config-additional-header", [h[@"X-Compat2"] isEqualToString:@"config"]);
        check("user-agent-sent", [h[@"hasUserAgent"] boolValue]);
        NSMutableURLRequest *hreq = [NSMutableURLRequest requestWithURL:U(@"/headers")];
        [hreq setValue:@"request" forHTTPHeaderField:@"X-Compat2"];
        r = run(s, hreq);
        check("request-header-wins", [J(r.data)[@"X-Compat2"] isEqualToString:@"request"]);
        r = run(s, [NSURLRequest requestWithURL:U(@"/gzip")]);
        check("gzip-decoded", [J(r.data)[@"compressed"] boolValue]);
        r = run(s, [NSURLRequest requestWithURL:U(@"/chunked")]);
        check("chunked", [[[NSString alloc] initWithData:r.data encoding:NSUTF8StringEncoding] isEqualToString:@"one,two,three"]);
        info([NSString stringWithFormat:@"chunked expectedContentLength=%lld", r.resp.expectedContentLength]);
        r = run(s, [NSURLRequest requestWithURL:U(@"/attachment")]);
        info([NSString stringWithFormat:@"suggestedFilename=%@", r.resp.suggestedFilename]);
        r = run(s, [NSURLRequest requestWithURL:U(@"/api/items")]);
        info([NSString stringWithFormat:@"suggestedFilename(items)=%@", r.resp.suggestedFilename]);

        // 6. cookies within a default session
        NSURLSession *cs = [NSURLSession sessionWithConfiguration:[NSURLSessionConfiguration defaultSessionConfiguration]];
        run(cs, [NSURLRequest requestWithURL:U(@"/cookie/set")]);
        r = run(cs, [NSURLRequest requestWithURL:U(@"/cookie/get")]);
        check("cookie-roundtrip", [J(r.data)[@"cookie"] isEqual:@"compat2=yes"]);

        // 7. errors
        r = run(s, [NSURLRequest requestWithURL:[NSURL URLWithString:@"http://127.0.0.1:9/"]]);
        check("connect-refused", [r.err.domain isEqualToString:NSURLErrorDomain] && r.err.code == NSURLErrorCannotConnectToHost && r.resp == nil && r.data == nil);
        check("error-failing-url", [r.err.userInfo[FAILING_URL_KEY] isEqual:[NSURL URLWithString:@"http://127.0.0.1:9/"]]);
        NSURLSessionConfiguration *fast = [NSURLSessionConfiguration ephemeralSessionConfiguration];
        fast.timeoutIntervalForRequest = 1;
        NSURLSession *fs = [NSURLSession sessionWithConfiguration:fast];
        r = run(fs, [NSURLRequest requestWithURL:U(@"/slow?ms=3000")]);
        check("timeout", r.err.code == NSURLErrorTimedOut);
        r = run(s, [NSURLRequest requestWithURL:[NSURL URLWithString:@"gopher://127.0.0.1/"]]);
        check("unsupported-scheme", r.err.code == NSURLErrorUnsupportedURL);

        // 8. cancel
        sem = dispatch_semaphore_create(0);
        __block NSError *cancelErr = nil;
        NSURLSessionDataTask *ct = [s dataTaskWithURL:U(@"/slow?ms=3000") completionHandler:^(NSData *d, NSURLResponse *resp, NSError *e) {
            cancelErr = e;
            dispatch_semaphore_signal(sem);
        }];
        check("state-suspended-before-resume", ct.state == NSURLSessionTaskStateSuspended);
        [ct resume];
        check("state-running", ct.state == NSURLSessionTaskStateRunning);
        [NSThread sleepForTimeInterval:0.3];
        [ct cancel];
        waitSem(sem, 10);
        check("cancel-error", [cancelErr.domain isEqualToString:NSURLErrorDomain] && cancelErr.code == NSURLErrorCancelled);
        check("state-completed", ct.state == NSURLSessionTaskStateCompleted);
        NSURLSessionDataTask *t2 = [s dataTaskWithURL:U(@"/api/items")];
        check("task-identifiers-increase", t2.taskIdentifier > ct.taskIdentifier);
        check("task-original-request", [t2.originalRequest.URL isEqual:U(@"/api/items")]);

        // 9. download with a completion handler: file exists during the handler, removed after
        sem = dispatch_semaphore_create(0);
        __block unsigned long long dlSize = 0;
        __block NSString *dlPath = nil;
        [[s downloadTaskWithURL:U(@"/blob?n=65536") completionHandler:^(NSURL *loc, NSURLResponse *resp, NSError *e) {
            dlPath = loc.path;
            dlSize = [[[NSFileManager defaultManager] attributesOfItemAtPath:loc.path error:nil] fileSize];
            dispatch_semaphore_signal(sem);
        }] resume];
        waitSem(sem, 20);
        [NSThread sleepForTimeInterval:0.3];
        check("download-size", dlSize == 65536);
        check("download-location-set", dlPath.length > 0);

        // 10. delegate-based data task: event order
        Recorder *rec = [Recorder new];
        NSURLSession *ds = [NSURLSession sessionWithConfiguration:cfg delegate:rec delegateQueue:nil];
        check("delegate-retained", ds.delegate == rec);
        [[ds dataTaskWithURL:U(@"/blob?n=200000")] resume];
        waitSem(rec.done, 20);
        info([NSString stringWithFormat:@"data-delegate events=%@", events(rec)]);
        check("data-delegate-bytes", rec.data.length == 200000 && rec.error == nil);

        // 11. delegate: cancel from didReceiveResponse
        rec = [Recorder new];
        rec.disposition = NSURLSessionResponseCancel;
        ds = [NSURLSession sessionWithConfiguration:cfg delegate:rec delegateQueue:nil];
        [[ds dataTaskWithURL:U(@"/api/items")] resume];
        waitSem(rec.done, 20);
        info([NSString stringWithFormat:@"disposition-cancel events=%@", events(rec)]);

        // 12. delegate: redirects reported, then refused
        rec = [Recorder new];
        ds = [NSURLSession sessionWithConfiguration:cfg delegate:rec delegateQueue:nil];
        [[ds dataTaskWithURL:U(@"/redirect/2")] resume];
        waitSem(rec.done, 20);
        info([NSString stringWithFormat:@"redirect events=%@", events(rec)]);
        rec = [Recorder new];
        rec.refuseRedirect = YES;
        ds = [NSURLSession sessionWithConfiguration:cfg delegate:rec delegateQueue:nil];
        NSURLSessionDataTask *rt = [ds dataTaskWithURL:U(@"/redirect/2")];
        [rt resume];
        waitSem(rec.done, 20);
        info([NSString stringWithFormat:@"redirect-refused events=%@ status=%ld", events(rec), (long)((NSHTTPURLResponse *)rt.response).statusCode]);

        // 13. delegate: download task
        rec = [Recorder new];
        ds = [NSURLSession sessionWithConfiguration:cfg delegate:rec delegateQueue:nil];
        [[ds downloadTaskWithURL:U(@"/blob?n=100000")] resume];
        waitSem(rec.done, 20);
        info([NSString stringWithFormat:@"download-delegate events=%@", events(rec)]);
        check("download-delegate-file", rec.sawDownloadFile && rec.downloadedBytes == 100000);

        // 14. delegate: upload progress, from a file
        rec = [Recorder new];
        ds = [NSURLSession sessionWithConfiguration:cfg delegate:rec delegateQueue:nil];
        NSString *upPath = [NSTemporaryDirectory() stringByAppendingPathComponent:@"compat2-upload.json"];
        [@"{\"file\":true}" writeToFile:upPath atomically:YES encoding:NSUTF8StringEncoding error:nil];
        NSMutableURLRequest *up = [NSMutableURLRequest requestWithURL:U(@"/api/echo")];
        up.HTTPMethod = @"POST";
        [[ds uploadTaskWithRequest:up fromFile:[NSURL fileURLWithPath:upPath]] resume];
        waitSem(rec.done, 20);
        info([NSString stringWithFormat:@"upload-delegate events=%@", events(rec)]);
        id upRecv = J(rec.data)[@"received"];
        check("upload-file-body", [upRecv isKindOfClass:[NSDictionary class]] && [upRecv[@"file"] boolValue] && rec.sentBytes == 13);

        // 15. completion-handler task on a delegate session: which delegate calls happen
        rec = [Recorder new];
        ds = [NSURLSession sessionWithConfiguration:cfg delegate:rec delegateQueue:nil];
        sem = dispatch_semaphore_create(0);
        [[ds dataTaskWithURL:U(@"/api/items") completionHandler:^(NSData *d, NSURLResponse *resp, NSError *e) {
            dispatch_semaphore_signal(sem);
        }] resume];
        waitSem(sem, 20);
        waitSem(rec.done, 2);
        info([NSString stringWithFormat:@"handler-on-delegate-session events=%@", events(rec)]);

        // 16. invalidation
        [ds finishTasksAndInvalidate];
        check("did-become-invalid", waitSem(rec.invalid, 10));
        BOOL threw = NO;
        @try { [ds dataTaskWithURL:U(@"/api/items")]; } @catch (NSException *e) { threw = YES; }
        info([NSString stringWithFormat:@"task-after-invalidate threw=%d", threw]);

        // 17. shared session
        r = run([NSURLSession sharedSession], [NSURLRequest requestWithURL:U(@"/api/items")]);
        check("shared-session", r.resp.statusCode == 200);
        check("shared-session-singleton", [NSURLSession sharedSession] == [NSURLSession sharedSession]);

        // 18. HTTPS to a public endpoint (optional)
        if (https) {
            r = run([NSURLSession sharedSession], [NSURLRequest requestWithURL:[NSURL URLWithString:@"https://example.com/"]]);
            check("https-example.com", r.err == nil && r.resp.statusCode == 200 &&
                                           [[[NSString alloc] initWithData:r.data encoding:NSUTF8StringEncoding] containsString:@"Example Domain"]);
            if (r.err) info([NSString stringWithFormat:@"https error %@", r.err]);
        }
        [s finishTasksAndInvalidate];
        if (failures) printf("RESULT FAIL %d\n", failures); else printf("RESULT PASS\n");
    }
    return failures ? 1 : 0;
}
