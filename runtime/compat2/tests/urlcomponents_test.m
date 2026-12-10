// urlcomponents_test.m - NSURLComponents / NSURLQueryItem behaviour, printed line by line.
// Built natively on macOS for the expected output (expected/urlcomponents_test.macos.txt) and with
// runtime/scripts/mac-cc for Darling + compat2; the outputs are compared with diff.
// SPDX-License-Identifier: MIT OR Apache-2.0
#import <Foundation/Foundation.h>
#if !__has_include(<Foundation/NSURLSession.h>)
#import "MacboxCompat2.h"
#endif
#include <stdio.h>

static NSString *S(id o) { return o ? [NSString stringWithFormat:@"%@", o] : @"(nil)"; }
static NSString *R(NSRange r) { return r.location == NSNotFound ? @"-" : [NSString stringWithFormat:@"%lu+%lu", (unsigned long)r.location, (unsigned long)r.length]; }
static NSString *items(NSArray<NSURLQueryItem *> *a) {
    if (!a) return @"(nil)";
    NSMutableArray *p = [NSMutableArray array];
    for (NSURLQueryItem *q in a) [p addObject:[NSString stringWithFormat:@"%@=%@", q.name, q.value ?: @"(nil)"]];
    return [NSString stringWithFormat:@"[%@]", [p componentsJoinedByString:@" "]];
}
static void dump(NSString *label, NSURLComponents *c) {
    if (!c) { printf("%s: nil components\n", label.UTF8String); return; }
    printf("%s: string=%s scheme=%s user=%s password=%s host=%s port=%s path=%s query=%s fragment=%s\n", label.UTF8String,
           S(c.string).UTF8String, S(c.scheme).UTF8String, S(c.user).UTF8String, S(c.password).UTF8String, S(c.host).UTF8String,
           S(c.port).UTF8String, S(c.path).UTF8String, S(c.query).UTF8String, S(c.fragment).UTF8String);
    printf("  encoded: user=%s host=%s path=%s query=%s fragment=%s items=%s\n", S(c.percentEncodedUser).UTF8String,
           S(c.percentEncodedHost).UTF8String, S(c.percentEncodedPath).UTF8String, S(c.percentEncodedQuery).UTF8String,
           S(c.percentEncodedFragment).UTF8String, items(c.queryItems).UTF8String);
    printf("  ranges: scheme=%s user=%s password=%s host=%s port=%s path=%s query=%s fragment=%s URL=%s\n", R(c.rangeOfScheme).UTF8String,
           R(c.rangeOfUser).UTF8String, R(c.rangeOfPassword).UTF8String, R(c.rangeOfHost).UTF8String, R(c.rangeOfPort).UTF8String,
           R(c.rangeOfPath).UTF8String, R(c.rangeOfQuery).UTF8String, R(c.rangeOfFragment).UTF8String, S(c.URL.absoluteString).UTF8String);
}

int main(void) {
    setvbuf(stdout, NULL, _IOLBF, 0);
    @autoreleasepool {
        dump(@"full", [NSURLComponents componentsWithString:@"https://us%20er:p%40ss@example.com:8443/a%20b/c;d?x=1&y=two%20words#frag%20x"]);
        dump(@"ipv6", [NSURLComponents componentsWithString:@"http://[::1]:8080/p"]);
        dump(@"empty-port", [NSURLComponents componentsWithString:@"http://h:/x"]);
        dump(@"relative", [NSURLComponents componentsWithString:@"dir/file.txt?q"]);
        dump(@"file", [NSURLComponents componentsWithString:@"file:///tmp/a.txt"]);
        dump(@"mailto", [NSURLComponents componentsWithString:@"mailto:someone@example.com"]);
        dump(@"invalid-space", [NSURLComponents componentsWithString:@"http://a b/"]);
        dump(@"empty-query", [NSURLComponents componentsWithString:@"http://h/p?"]);
        dump(@"double-amp", [NSURLComponents componentsWithString:@"http://h/p?a&&b=&=c"]);
        dump(@"from-url", [NSURLComponents componentsWithURL:[NSURL URLWithString:@"sub/x?y=1" relativeToURL:[NSURL URLWithString:@"http://h/base/"]]
                                     resolvingAgainstBaseURL:YES]);
        dump(@"from-url-unresolved", [NSURLComponents componentsWithURL:[NSURL URLWithString:@"sub/x?y=1" relativeToURL:[NSURL URLWithString:@"http://h/base/"]]
                                                resolvingAgainstBaseURL:NO]);

        NSURLComponents *b = [[NSURLComponents alloc] init];
        dump(@"init", b);
        b.scheme = @"https";
        b.host = @"api.example.com";
        b.path = @"/v1/search items;x";
        b.queryItems = @[ [NSURLQueryItem queryItemWithName:@"q" value:@"a b+c&d=e/f?g"], [NSURLQueryItem queryItemWithName:@"flag" value:nil],
                          [NSURLQueryItem queryItemWithName:@"empty" value:@""], [NSURLQueryItem queryItemWithName:@"ü" value:@"é#"] ];
        b.fragment = @"sec 2";
        b.user = @"me:you@";
        dump(@"built", b);
        b.queryItems = @[];
        dump(@"items-empty", b);
        b.queryItems = nil;
        b.port = @443;
        dump(@"items-nil-port", b);
        b.host = @"::1";
        dump(@"host-ipv6-set", b);
        NSURLComponents *rel = [NSURLComponents new];
        rel.host = @"h";
        rel.path = @"relative";
        dump(@"host-with-relative-path", rel);
        NSURLComponents *dbl = [NSURLComponents new];
        dbl.path = @"//double";
        dump(@"no-host-double-slash-path", dbl);
        NSURLComponents *pe = [NSURLComponents componentsWithString:@"http://h/"];
        pe.percentEncodedQuery = @"a=%20b&c";
        pe.percentEncodedPath = @"/x%2Fy";
        dump(@"percent-setters", pe);
        pe.percentEncodedQueryItems = @[ [NSURLQueryItem queryItemWithName:@"k%20" value:@"v%26"] ];
        dump(@"percent-items", pe);
        NSURLComponents *copy = [pe copy];
        printf("copy equal=%d same=%d\n", [copy isEqual:pe], copy == pe);
        NSURLQueryItem *q1 = [[NSURLQueryItem alloc] initWithName:@"n" value:@"v"];
        NSURLQueryItem *q2 = [NSURLQueryItem queryItemWithName:@"n" value:@"v"];
        printf("item equal=%d class-ok=%d name=%s value=%s nilvalue=%s\n", [q1 isEqual:q2], [q1 isKindOfClass:[NSURLQueryItem class]],
               q1.name.UTF8String, q1.value.UTF8String, S([NSURLQueryItem queryItemWithName:@"x" value:nil].value).UTF8String);
        NSURL *base = [NSURL URLWithString:@"http://h/dir/"];
        NSURLComponents *r2 = [NSURLComponents componentsWithString:@"page?x=1"];
        printf("URLRelativeToURL=%s\n", [r2 URLRelativeToURL:base].absoluteString.UTF8String);
    }
    return 0;
}
