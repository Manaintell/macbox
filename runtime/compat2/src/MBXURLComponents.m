/* macbox compat2 - NSURLComponents and NSURLQueryItem for Darling.
 * SPDX-License-Identifier: MIT OR Apache-2.0
 * Written from scratch for macbox from RFC 3986 and the public NSURLComponents documentation.
 * Darling's Foundation exports both classes, but NSURLComponents implements only scheme, host and
 * URL, and NSURLQueryItem has no methods at all. +alloc/+allocWithZone: on the two classes hand
 * out private subclasses with their own storage, so code that subclasses or type-checks against
 * the public classes keeps working. */
#import "MBXCommon.h"
#import "../include/MacboxCompat2.h"
#include <ctype.h>
#include <string.h>

/* ------------------------------------------------------------------------------------------ */
#pragma mark Percent encoding (RFC 3986 character classes, as used by Foundation's URL*Allowed sets)

typedef enum { MBXCompUser, MBXCompPassword, MBXCompHost, MBXCompPath, MBXCompQuery, MBXCompFragment, MBXCompQueryItem } MBXComp;

static BOOL is_unreserved(unsigned char c) {
    return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') || c == '-' || c == '.' || c == '_' || c == '~';
}
static BOOL is_subdelim(unsigned char c) { return c && strchr("!$&'()*+,;=", c) != NULL; }

static BOOL allowed(MBXComp comp, unsigned char c) {
    if (is_unreserved(c)) return YES;
    switch (comp) {
    /* as observed on macOS 26: setUser:/setPassword: leave ':' alone, setPath: leaves ';' alone,
     * setHost: encodes ':' unless the host is a bracketed IP literal */
    case MBXCompUser:
    case MBXCompPassword: return is_subdelim(c) || c == ':';
    case MBXCompHost: return is_subdelim(c) || c == '[' || c == ']';
    case MBXCompPath: return is_subdelim(c) || c == ':' || c == '@' || c == '/';
    case MBXCompQuery:
    case MBXCompFragment: return is_subdelim(c) || c == ':' || c == '@' || c == '/' || c == '?';
    case MBXCompQueryItem: return (is_subdelim(c) && c != '&' && c != '=') || c == ':' || c == '@' || c == '/' || c == '?';
    }
    return NO;
}

static NSString *encode(NSString *s, MBXComp comp) {
    if (!s) return nil;
    const unsigned char *u = (const unsigned char *)s.UTF8String;
    NSMutableString *out = [NSMutableString stringWithCapacity:s.length];
    for (; *u; u++) {
        if (allowed(comp, *u)) [out appendFormat:@"%c", *u];
        else [out appendFormat:@"%%%02X", *u];
    }
    return out;
}

static NSString *decode(NSString *s) {
    if (!s) return nil;
    if ([s rangeOfString:@"%"].location == NSNotFound) return s;
    NSData *utf8 = [s dataUsingEncoding:NSUTF8StringEncoding];
    const unsigned char *p = utf8.bytes;
    NSUInteger n = utf8.length;
    NSMutableData *out = [NSMutableData dataWithCapacity:n];
    for (NSUInteger i = 0; i < n; i++) {
        unsigned char c = p[i];
        if (c == '%' && i + 2 < n) {
            int hi = -1, lo = -1;
            unsigned char a = p[i + 1], b = p[i + 2];
            hi = (a >= '0' && a <= '9') ? a - '0' : (a >= 'a' && a <= 'f') ? a - 'a' + 10 : (a >= 'A' && a <= 'F') ? a - 'A' + 10 : -1;
            lo = (b >= '0' && b <= '9') ? b - '0' : (b >= 'a' && b <= 'f') ? b - 'a' + 10 : (b >= 'A' && b <= 'F') ? b - 'A' + 10 : -1;
            if (hi < 0 || lo < 0) return nil;
            unsigned char v = (unsigned char)(hi * 16 + lo);
            [out appendBytes:&v length:1];
            i += 2;
        } else if (c == '%') {
            return nil;
        } else {
            [out appendBytes:&c length:1];
        }
    }
    return [[NSString alloc] initWithData:out encoding:NSUTF8StringEncoding];
}

/* A URL string may contain only these ASCII characters (plus valid %XX escapes). */
static BOOL valid_url_chars(NSString *s) {
    const unsigned char *u = (const unsigned char *)s.UTF8String;
    for (NSUInteger i = 0; u[i]; i++) {
        unsigned char c = u[i];
        if (is_unreserved(c) || is_subdelim(c) || (c && strchr(":/?#[]@", c))) continue;
        if (c == '%' && isxdigit(u[i + 1]) && isxdigit(u[i + 2])) { i += 2; continue; }
        return NO;
    }
    return YES;
}

static BOOL valid_encoded(NSString *s, MBXComp comp) {
    const unsigned char *u = (const unsigned char *)s.UTF8String;
    for (NSUInteger i = 0; u[i]; i++) {
        if (u[i] == '%' && isxdigit(u[i + 1]) && isxdigit(u[i + 2])) { i += 2; continue; }
        if (comp == MBXCompHost && u[i] == ':') continue; /* port-less IP literals in percentEncodedHost */
        if (!allowed(comp == MBXCompQueryItem ? MBXCompQuery : comp, u[i])) return NO;
    }
    return YES;
}

/* ------------------------------------------------------------------------------------------ */
#pragma mark NSURLQueryItem

@interface MBXURLQueryItem : NSURLQueryItem {
    NSString *_name, *_value;
}
@end

@implementation MBXURLQueryItem
+ (BOOL)supportsSecureCoding { return YES; }
- (instancetype)initWithName:(NSString *)name value:(NSString *)value {
    _name = [name copy] ?: @"";
    _value = [value copy];
    return self;
}
- (instancetype)init { return [self initWithName:@"" value:nil]; }
- (NSString *)name { return _name; }
- (NSString *)value { return _value; }
- (id)copyWithZone:(NSZone *)z { return self; }
- (BOOL)isEqual:(id)o {
    if (o == self) return YES;
    if (![o isKindOfClass:[NSURLQueryItem class]]) return NO;
    NSURLQueryItem *q = o;
    return [_name isEqualToString:q.name] && (_value == q.value || [_value isEqualToString:q.value]);
}
- (NSUInteger)hash { return _name.hash ^ _value.hash; }
- (NSString *)description {
    return [NSString stringWithFormat:@"<NSURLQueryItem %p> {name = %@, value = %@}", self, _name, _value ?: @"(null)"];
}
- (void)encodeWithCoder:(NSCoder *)c {
    [(id)c encodeObject:_name forKey:@"NS.name"];
    [(id)c encodeObject:_value forKey:@"NS.value"];
}
- (instancetype)initWithCoder:(NSCoder *)c {
    return [self initWithName:[(id)c decodeObjectForKey:@"NS.name"] value:[(id)c decodeObjectForKey:@"NS.value"]];
}
@end

/* ------------------------------------------------------------------------------------------ */
#pragma mark NSURLComponents

@interface MBXURLComponents : NSURLComponents {
    /* stored percent-encoded, as in the URL string; nil means "absent" */
    NSString *_scheme, *_user, *_password, *_host, *_path, *_query, *_fragment;
    NSNumber *_port;
    BOOL _emptyPort; /* 'http://h:/' keeps its ':' in the string, as on macOS */
}
@end

@implementation MBXURLComponents

- (instancetype)init { _path = @""; return self; }

/* RFC 3986 split of a URL string into ranges: scheme, user, password, host, port, path, query,
 * fragment (NSNotFound when absent). Returns NO for strings NSURLComponents rejects. */
static BOOL parse_ranges(NSString *s, NSRange r[8], BOOL *emptyPort) {
    NSRange none = NSMakeRange(NSNotFound, 0);
    for (int i = 0; i < 8; i++) r[i] = none;
    if (emptyPort) *emptyPort = NO;
    if (!s || !valid_url_chars(s)) return NO;
    NSUInteger n = s.length, pos = 0;
    /* scheme: letters, digits, + - . before the first ':' that precedes any '/', '?' or '#' */
    NSRange colon = [s rangeOfString:@":"];
    NSRange stop = [s rangeOfCharacterFromSet:[NSCharacterSet characterSetWithCharactersInString:@"/?#"]];
    if (colon.location != NSNotFound && colon.location > 0 && (stop.location == NSNotFound || colon.location < stop.location)) {
        BOOL ok = isalpha([s characterAtIndex:0]);
        for (NSUInteger i = 0; ok && i < colon.location; i++) {
            unichar c = [s characterAtIndex:i];
            ok = isalnum(c) || c == '+' || c == '-' || c == '.';
        }
        if (ok) { r[0] = NSMakeRange(0, colon.location); pos = colon.location + 1; }
    }
    /* fragment and query bound the rest */
    NSUInteger end = n;
    NSRange hash = [s rangeOfString:@"#" options:0 range:NSMakeRange(pos, n - pos)];
    if (hash.location != NSNotFound) { r[7] = NSMakeRange(hash.location + 1, n - hash.location - 1); end = hash.location; }
    NSRange q = [s rangeOfString:@"?" options:0 range:NSMakeRange(pos, end - pos)];
    if (q.location != NSNotFound) { r[6] = NSMakeRange(q.location + 1, end - q.location - 1); end = q.location; }
    /* authority */
    if (end - pos >= 2 && [s characterAtIndex:pos] == '/' && [s characterAtIndex:pos + 1] == '/') {
        NSUInteger a = pos + 2;
        NSRange slash = [s rangeOfString:@"/" options:0 range:NSMakeRange(a, end - a)];
        NSUInteger aEnd = slash.location == NSNotFound ? end : slash.location;
        NSUInteger hostStart = a;
        NSRange at = [s rangeOfString:@"@" options:NSBackwardsSearch range:NSMakeRange(a, aEnd - a)];
        if (at.location != NSNotFound) {
            NSRange c2 = [s rangeOfString:@":" options:0 range:NSMakeRange(a, at.location - a)];
            if (c2.location != NSNotFound) {
                r[1] = NSMakeRange(a, c2.location - a);
                r[2] = NSMakeRange(c2.location + 1, at.location - c2.location - 1);
            } else r[1] = NSMakeRange(a, at.location - a);
            hostStart = at.location + 1;
        }
        NSUInteger hostEnd = aEnd;
        if (hostStart < aEnd && [s characterAtIndex:hostStart] == '[') {
            NSRange close = [s rangeOfString:@"]" options:0 range:NSMakeRange(hostStart, aEnd - hostStart)];
            if (close.location == NSNotFound) return NO;
            hostEnd = close.location + 1;
            if (hostEnd < aEnd && [s characterAtIndex:hostEnd] != ':') return NO;
        } else {
            NSRange pc = [s rangeOfString:@":" options:NSBackwardsSearch range:NSMakeRange(hostStart, aEnd - hostStart)];
            if (pc.location != NSNotFound) hostEnd = pc.location;
        }
        r[3] = NSMakeRange(hostStart, hostEnd - hostStart);
        if (hostEnd < aEnd) { /* ":port" */
            NSRange pr = NSMakeRange(hostEnd + 1, aEnd - hostEnd - 1);
            for (NSUInteger i = pr.location; i < NSMaxRange(pr); i++) if (!isdigit([s characterAtIndex:i])) return NO;
            if (pr.length) r[4] = pr;
            else if (emptyPort) *emptyPort = YES;
        }
        pos = aEnd;
    }
    r[5] = NSMakeRange(pos, end - pos);
    return YES;
}

- (BOOL)mbx_parse:(NSString *)s {
    NSRange r[8];
    BOOL emptyPort = NO;
    if (!parse_ranges(s, r, &emptyPort)) return NO;
    if (r[0].location != NSNotFound) _scheme = [s substringWithRange:r[0]];
    if (r[1].location != NSNotFound) _user = [s substringWithRange:r[1]];
    if (r[2].location != NSNotFound) _password = [s substringWithRange:r[2]];
    if (r[3].location != NSNotFound) _host = [s substringWithRange:r[3]];
    if (r[4].location != NSNotFound) _port = @([s substringWithRange:r[4]].integerValue);
    _path = [s substringWithRange:r[5]];
    if (r[6].location != NSNotFound) _query = [s substringWithRange:r[6]];
    if (r[7].location != NSNotFound) _fragment = [s substringWithRange:r[7]];
    _emptyPort = emptyPort;
    return YES;
}

- (instancetype)initWithString:(NSString *)s {
    if (![self mbx_parse:s]) return nil;
    return self;
}
- (instancetype)initWithURL:(NSURL *)url resolvingAgainstBaseURL:(BOOL)resolve {
    NSString *s = resolve ? url.absoluteString : url.relativeString;
    return [self initWithString:s];
}

- (id)copyWithZone:(NSZone *)z {
    MBXURLComponents *c = [[MBXURLComponents alloc] init];
    c->_scheme = _scheme; c->_user = _user; c->_password = _password; c->_host = _host;
    c->_port = _port; c->_path = _path; c->_query = _query; c->_fragment = _fragment; c->_emptyPort = _emptyPort;
    return c;
}

/* builds the string; fills ranges[0..7] = scheme,user,password,host,port,path,query,fragment */
- (NSString *)mbx_stringWithRanges:(NSRange *)ranges {
    NSRange none = NSMakeRange(NSNotFound, 0);
    NSRange rr[8] = {none, none, none, none, none, none, none, none};
    NSMutableString *r = [NSMutableString string];
    BOOL hasAuthority = _user || _password || _host || _port;
    if (hasAuthority && _path.length && ![_path hasPrefix:@"/"]) return nil;
    if (!hasAuthority && [_path hasPrefix:@"//"]) return nil;
    NSString *dh = decode(_host);
    if (dh && ![dh hasPrefix:@"["] && [dh rangeOfString:@":"].location != NSNotFound) return nil; /* e.g. setHost:@"::1" */
    if (_scheme) { rr[0] = NSMakeRange(r.length, _scheme.length); [r appendFormat:@"%@:", _scheme]; }
    if (hasAuthority) {
        [r appendString:@"//"];
        if (_user || _password) {
            if (_user) { rr[1] = NSMakeRange(r.length, _user.length); [r appendString:_user]; }
            if (_password) { [r appendString:@":"]; rr[2] = NSMakeRange(r.length, _password.length); [r appendString:_password]; }
            [r appendString:@"@"];
        }
        if (_host) { rr[3] = NSMakeRange(r.length, _host.length); [r appendString:_host]; }
        if (_port) { [r appendString:@":"]; NSString *p = _port.stringValue; rr[4] = NSMakeRange(r.length, p.length); [r appendString:p]; }
        else if (_emptyPort) [r appendString:@":"];
    }
    if (_path) { rr[5] = NSMakeRange(r.length, _path.length); [r appendString:_path]; }
    if (_query) { [r appendString:@"?"]; rr[6] = NSMakeRange(r.length, _query.length); [r appendString:_query]; }
    if (_fragment) { [r appendString:@"#"]; rr[7] = NSMakeRange(r.length, _fragment.length); [r appendString:_fragment]; }
    if (ranges) memcpy(ranges, rr, sizeof rr);
    return r;
}

- (NSString *)string { return [self mbx_stringWithRanges:NULL]; }
- (NSURL *)URL { NSString *s = self.string; return s ? [NSURL URLWithString:s] : nil; }
- (NSURL *)URLRelativeToURL:(NSURL *)base { NSString *s = self.string; return s ? [NSURL URLWithString:s relativeToURL:base] : nil; }

/* macOS reports ranges by parsing the resulting string (so a user "a:b" shows up as user + password) */
- (NSRange)mbx_range:(int)i {
    NSRange r[8];
    NSString *str = [self mbx_stringWithRanges:NULL];
    return str && parse_ranges(str, r, NULL) ? r[i] : NSMakeRange(NSNotFound, 0);
}
- (NSRange)rangeOfScheme { return [self mbx_range:0]; }
- (NSRange)rangeOfUser { return [self mbx_range:1]; }
- (NSRange)rangeOfPassword { return [self mbx_range:2]; }
- (NSRange)rangeOfHost { return [self mbx_range:3]; }
- (NSRange)rangeOfPort { return [self mbx_range:4]; }
- (NSRange)rangeOfPath { return [self mbx_range:5]; }
- (NSRange)rangeOfQuery { return [self mbx_range:6]; }
- (NSRange)rangeOfFragment { return [self mbx_range:7]; }

- (NSString *)scheme { return _scheme; }
- (void)setScheme:(NSString *)s {
    if (s) {
        BOOL ok = s.length && isalpha([s characterAtIndex:0]);
        for (NSUInteger i = 0; ok && i < s.length; i++) { unichar c = [s characterAtIndex:i]; ok = c < 128 && (isalnum(c) || c == '+' || c == '-' || c == '.'); }
        if (!ok) [NSException raise:NSInvalidArgumentException format:@"invalid characters in scheme"];
    }
    _scheme = [s copy];
}
- (NSString *)user { return decode(_user); }
- (void)setUser:(NSString *)s { _user = encode(s, MBXCompUser); }
- (NSString *)password { return decode(_password); }
- (void)setPassword:(NSString *)s { _password = encode(s, MBXCompPassword); }
- (NSString *)host { return decode(_host); }
- (void)setHost:(NSString *)s {
    if (s && [s hasPrefix:@"["] && [s hasSuffix:@"]"]) { /* IP literal: kept as is */
        _host = [s copy];
        return;
    }
    _host = encode(s, MBXCompHost);
}
- (NSNumber *)port { return _port; }
- (void)setPort:(NSNumber *)p {
    _emptyPort = NO;
    if (p && p.integerValue < 0) [NSException raise:NSInvalidArgumentException format:@"negative port number"];
    _port = [p copy];
}
- (NSString *)path { return decode(_path) ?: _path; }
- (void)setPath:(NSString *)s { _path = s ? encode(s, MBXCompPath) : @""; }
- (NSString *)query { return decode(_query); }
- (void)setQuery:(NSString *)s { _query = encode(s, MBXCompQuery); }
- (NSString *)fragment { return decode(_fragment); }
- (void)setFragment:(NSString *)s { _fragment = encode(s, MBXCompFragment); }

#define MBX_ENCODED_ACCESSORS(Name, ivar, comp)                                                         \
    -(NSString *)percentEncoded##Name { return ivar; }                                                  \
    -(void)setPercentEncoded##Name : (NSString *)s {                                                    \
        if (s && !valid_encoded(s, comp))                                                               \
            [NSException raise:NSInvalidArgumentException format:@"invalid characters in percentEncoded" #Name]; \
        ivar = [s copy];                                                                                \
    }
MBX_ENCODED_ACCESSORS(User, _user, MBXCompUser)
MBX_ENCODED_ACCESSORS(Password, _password, MBXCompPassword)
MBX_ENCODED_ACCESSORS(Host, _host, MBXCompHost)
MBX_ENCODED_ACCESSORS(Query, _query, MBXCompQuery)
MBX_ENCODED_ACCESSORS(Fragment, _fragment, MBXCompFragment)
- (NSString *)percentEncodedPath { return _path; }
- (void)setPercentEncodedPath:(NSString *)s {
    if (s && !valid_encoded(s, MBXCompPath)) [NSException raise:NSInvalidArgumentException format:@"invalid characters in percentEncodedPath"];
    _path = [s copy] ?: @"";
}

- (NSArray *)mbx_itemsDecoding:(BOOL)dec {
    if (!_query) return nil;
    NSMutableArray *items = [NSMutableArray array];
    if (_query.length == 0) return items;
    for (NSString *part in [_query componentsSeparatedByString:@"&"]) {
        NSRange eq = [part rangeOfString:@"="];
        NSString *n = eq.location == NSNotFound ? part : [part substringToIndex:eq.location];
        NSString *v = eq.location == NSNotFound ? nil : [part substringFromIndex:eq.location + 1];
        if (dec) { n = decode(n) ?: n; v = v ? (decode(v) ?: v) : nil; }
        [items addObject:[[MBXURLQueryItem alloc] initWithName:n value:v]];
    }
    return items;
}
- (NSArray *)queryItems { return [self mbx_itemsDecoding:YES]; }
- (NSArray *)percentEncodedQueryItems { return [self mbx_itemsDecoding:NO]; }
- (void)mbx_setItems:(NSArray *)items encoding:(BOOL)enc {
    if (!items) { _query = nil; return; }
    NSMutableArray *parts = [NSMutableArray array];
    for (NSURLQueryItem *it in items) {
        NSString *n = enc ? encode(it.name ?: @"", MBXCompQueryItem) : (it.name ?: @"");
        NSString *v = it.value ? (enc ? encode(it.value, MBXCompQueryItem) : it.value) : nil;
        if (!enc && (!valid_encoded(n, MBXCompQueryItem) || (v && !valid_encoded(v, MBXCompQueryItem))))
            [NSException raise:NSInvalidArgumentException format:@"invalid characters in percentEncodedQueryItems"];
        [parts addObject:v ? [NSString stringWithFormat:@"%@=%@", n, v] : n];
    }
    _query = [parts componentsJoinedByString:@"&"];
}
- (void)setQueryItems:(NSArray *)items { [self mbx_setItems:items encoding:YES]; }
- (void)setPercentEncodedQueryItems:(NSArray *)items { [self mbx_setItems:items encoding:NO]; }

- (BOOL)isEqual:(id)o {
    if (o == self) return YES;
    if (![o isKindOfClass:[NSURLComponents class]]) return NO;
    NSString *a = self.string, *b = [o string];
    return a == b || [a isEqualToString:b];
}
- (NSUInteger)hash { return self.string.hash; }
- (NSString *)description {
    return [NSString stringWithFormat:@"<NSURLComponents %p> {scheme = %@, user = %@, password = %@, host = %@, port = %@, path = %@, query = %@, fragment = %@}",
                                      self, _scheme ?: @"(null)", self.user ?: @"(null)", self.password ?: @"(null)", self.host ?: @"(null)",
                                      _port ?: @"(null)", self.path, self.query ?: @"(null)", self.fragment ?: @"(null)"];
}
@end

/* ------------------------------------------------------------------------------------------ */
#pragma mark Installation

static IMP orig_alloc, orig_allocWithZone;
static Class base_components, base_query_item;

static Class redirect_class(Class cls) {
    if (cls == base_components) return [MBXURLComponents class];
    if (cls == base_query_item) return [MBXURLQueryItem class];
    return cls;
}
/* +alloc/+allocWithZone: return a +1 object: say so to ARC on both sides */
typedef id (*MBXAllocWithZoneIMP)(Class, SEL, NSZone *) __attribute__((ns_returns_retained));
static id swap_alloc(Class self, SEL _cmd) __attribute__((ns_returns_retained));
static id swap_alloc(Class self, SEL _cmd) {
    return ((MBXAllocWithZoneIMP)orig_allocWithZone)(redirect_class(self), @selector(allocWithZone:), NULL);
}
static id swap_allocWithZone(Class self, SEL _cmd, NSZone *z) __attribute__((ns_returns_retained));
static id swap_allocWithZone(Class self, SEL _cmd, NSZone *z) {
    return ((MBXAllocWithZoneIMP)orig_allocWithZone)(redirect_class(self), @selector(allocWithZone:), z);
}
static id comp_with_string(Class self, SEL _cmd, NSString *s) { return [[self alloc] initWithString:s]; }
static id comp_with_url(Class self, SEL _cmd, NSURL *u, BOOL r) { return [[self alloc] initWithURL:u resolvingAgainstBaseURL:r]; }
static id item_with(Class self, SEL _cmd, NSString *n, NSString *v) { return [[self alloc] initWithName:n value:v]; }

void mbx_install_components(void) {
    base_components = objc_getClass("NSURLComponents");
    base_query_item = objc_getClass("NSURLQueryItem");
    if (!base_components || !base_query_item) { MBX_LOG("NSURLComponents/NSURLQueryItem missing"); return; }
    if (!getenv("MACBOX_COMPAT2_FORCE") && class_respondsToSelector(base_components, @selector(queryItems)) &&
        class_respondsToSelector(base_query_item, @selector(name))) {
        MBX_LOG("Darling implements NSURLComponents; components not installed");
        return;
    }
    Class nsobject = [NSObject class];
    orig_alloc = method_getImplementation(class_getClassMethod(nsobject, @selector(alloc)));
    orig_allocWithZone = method_getImplementation(class_getClassMethod(nsobject, @selector(allocWithZone:)));
    (void)orig_alloc;
    Class classes[2] = {base_components, base_query_item};
    for (int i = 0; i < 2; i++) {
        mbx_replace(classes[i], YES, @selector(alloc), (IMP)swap_alloc, "@@:");
        mbx_replace(classes[i], YES, @selector(allocWithZone:), (IMP)swap_allocWithZone, "@@:^v");
    }
    mbx_replace(base_components, YES, @selector(componentsWithString:), (IMP)comp_with_string, "@@:@");
    mbx_replace(base_components, YES, @selector(componentsWithURL:resolvingAgainstBaseURL:), (IMP)comp_with_url, "@@:@c");
    mbx_replace(base_query_item, YES, @selector(queryItemWithName:value:), (IMP)item_with, "@@:@@");
}
