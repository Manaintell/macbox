/* macbox compat2 - fixes for Darling Foundation bugs listed in runtime/sdk/README.md.
 * SPDX-License-Identifier: MIT OR Apache-2.0
 * Written from scratch for macbox. Each fix is installed only when a small probe at load time
 * shows the bug in the running Darling, so a Darling that fixes it keeps its own code.
 *
 *  indexset   NSMutableIndexSet: adding an index that follows a non-first range (e.g. {0,2}+3)
 *             inserted the new range before it, leaving ranges out of order; firstIndex,
 *             lastIndex, containsIndex: were then wrong. The mutators are wrapped: compat2
 *             computes the normalised range list itself and rebuilds the set through the one
 *             insertion path that is correct in Darling (prepending ranges in descending order).
 *  lines      -[NSString enumerateLinesUsingBlock:] called the block once per character and
 *             -enumerateSubstringsInRange:options:usingBlock: ignored NSStringEnumerationByLines
 *             (whose value is 0). Lines, paragraphs and composed character sequences are now
 *             enumerated by compat2; words and sentences still go to Darling.
 *  prefix     -[NSString commonPrefixWithString:options:] always returned @"".
 *  json       NSJSONSerialization's writer ignored NSJSONWritingSortedKeys and escaped only
 *             quote and backslash. compat2 replaces the writer (+dataWithJSONObject:options:error:,
 *             +writeJSONObject:toStream:options:error:, +isValidJSONObject:) with one that follows
 *             macOS output: escaping, "\/", pretty-print layout, number formatting, sorted keys.
 *  calendar   NSCalendarIdentifierGregorian (and the other NSCalendarIdentifier* constants) held
 *             their own names, e.g. @"NSCalendarIdentifierGregorian", so
 *             -initWithCalendarIdentifier: returned nil. The constants are rewritten in place to
 *             the CLDR identifiers macOS uses (@"gregorian", ...).
 *  subpaths   -[NSFileManager subpathsOfDirectoryAtPath:error:] and -subpathsAtPath: returned bare
 *             names instead of paths relative to the directory.
 *  remove     A failed -[NSFileManager removeItemAtPath:error:] reported NSPOSIXErrorDomain; macOS
 *             reports NSCocoaErrorDomain (NSFileNoSuchFileError etc.) with NSUnderlyingError. */
#import "MBXCommon.h"
#include <string.h>
#include <stdlib.h>
#include <stdio.h>
#include <math.h>
#include <errno.h>
#include <unistd.h>
#include <stdarg.h>
#include <sys/stat.h>

/* CoreFoundation booleans (CFBoolean singletons; the clean-room CF header does not declare them) */
extern const void *const kCFBooleanTrue;
extern const void *const kCFBooleanFalse;

/* ------------------------------------------------------------------------------------------ */
#pragma mark NSMutableIndexSet

static IMP is_orig_removeAll, is_orig_addRange;

typedef struct { NSRange *r; NSUInteger n, cap; } RangeVec;
static void rv_push(RangeVec *v, NSRange r) {
    if (!r.length) return;
    if (v->n == v->cap) { v->cap = v->cap ? v->cap * 2 : 8; v->r = realloc(v->r, v->cap * sizeof(NSRange)); }
    v->r[v->n++] = r;
}
static int cmp_range(const void *a, const void *b) {
    NSUInteger x = ((const NSRange *)a)->location, y = ((const NSRange *)b)->location;
    return x < y ? -1 : x > y;
}
static void rv_normalise(RangeVec *v) {
    if (v->n < 2) return;
    qsort(v->r, v->n, sizeof(NSRange), cmp_range);
    NSUInteger w = 0;
    for (NSUInteger i = 1; i < v->n; i++) {
        NSRange *cur = &v->r[w];
        NSUInteger end = NSMaxRange(*cur);
        if (v->r[i].location <= end) { /* overlapping or adjacent */
            NSUInteger e2 = NSMaxRange(v->r[i]);
            if (e2 > end) cur->length = e2 - cur->location;
        } else v->r[++w] = v->r[i];
    }
    v->n = w + 1;
}
static RangeVec rv_of(NSIndexSet *s) {
    __block RangeVec v = {0};
    [s enumerateRangesUsingBlock:^(NSRange r, BOOL *stop) { rv_push(&v, r); }];
    rv_normalise(&v); /* defensive: tolerate a list that is already out of order */
    return v;
}
static void rv_subtract(RangeVec *v, NSRange cut) {
    RangeVec out = {0};
    for (NSUInteger i = 0; i < v->n; i++) {
        NSRange r = v->r[i];
        NSUInteger rs = r.location, re = NSMaxRange(r), cs = cut.location, ce = NSMaxRange(cut);
        if (ce <= rs || cs >= re) { rv_push(&out, r); continue; }
        if (cs > rs) rv_push(&out, NSMakeRange(rs, cs - rs));
        if (ce < re) rv_push(&out, NSMakeRange(ce, re - ce));
    }
    free(v->r);
    *v = out;
}
static void rebuild(NSMutableIndexSet *self, RangeVec *v) {
    rv_normalise(v);
    ((void (*)(id, SEL))is_orig_removeAll)(self, @selector(removeAllIndexes));
    for (NSUInteger i = v->n; i-- > 0;) /* descending: each range is prepended */
        ((void (*)(id, SEL, NSRange))is_orig_addRange)(self, @selector(addIndexesInRange:), v->r[i]);
    free(v->r);
}
static void is_addRange(NSMutableIndexSet *self, SEL _cmd, NSRange r) {
    if (!r.length) return;
    if (r.location == NSNotFound || NSMaxRange(r) < r.location)
        [NSException raise:NSRangeException format:@"%s: Range {%lu, %lu} exceeds maximum index value of NSNotFound - 1",
                                                   sel_getName(_cmd), (unsigned long)r.location, (unsigned long)r.length];
    RangeVec v = rv_of(self);
    rv_push(&v, r);
    rebuild(self, &v);
}
static void is_addIndex(NSMutableIndexSet *self, SEL _cmd, NSUInteger i) { is_addRange(self, @selector(addIndexesInRange:), NSMakeRange(i, 1)); }
static void is_addIndexes(NSMutableIndexSet *self, SEL _cmd, NSIndexSet *other) {
    if (!other.count) return;
    RangeVec v = rv_of(self), o = rv_of(other);
    for (NSUInteger i = 0; i < o.n; i++) rv_push(&v, o.r[i]);
    free(o.r);
    rebuild(self, &v);
}
static void is_removeRange(NSMutableIndexSet *self, SEL _cmd, NSRange r) {
    if (!r.length) return;
    RangeVec v = rv_of(self);
    rv_subtract(&v, r);
    rebuild(self, &v);
}
static void is_removeIndex(NSMutableIndexSet *self, SEL _cmd, NSUInteger i) { is_removeRange(self, @selector(removeIndexesInRange:), NSMakeRange(i, 1)); }
static void is_removeIndexes(NSMutableIndexSet *self, SEL _cmd, NSIndexSet *other) {
    if (!other.count) return;
    RangeVec v = rv_of(self), o = rv_of(other);
    for (NSUInteger i = 0; i < o.n; i++) rv_subtract(&v, o.r[i]);
    free(o.r);
    rebuild(self, &v);
}
static void is_shift(NSMutableIndexSet *self, SEL _cmd, NSUInteger start, NSInteger delta) {
    RangeVec v = rv_of(self), out = {0};
    if (delta < 0) {
        NSUInteger d = (NSUInteger)(-delta);
        NSUInteger cutStart = start >= d ? start - d : 0;
        rv_subtract(&v, NSMakeRange(cutStart, start - cutStart)); /* indexes shifted over are lost */
    }
    for (NSUInteger i = 0; i < v.n; i++) {
        NSRange r = v.r[i];
        if (NSMaxRange(r) <= start) { rv_push(&out, r); continue; }
        if (r.location < start) { rv_push(&out, NSMakeRange(r.location, start - r.location)); r = NSMakeRange(start, NSMaxRange(r) - start); }
        NSInteger loc = (NSInteger)r.location + delta;
        if (loc < 0) { if ((NSInteger)NSMaxRange(r) + delta <= 0) continue; r.length = (NSUInteger)((NSInteger)NSMaxRange(r) + delta); loc = 0; }
        rv_push(&out, NSMakeRange((NSUInteger)loc, r.length));
    }
    free(v.r);
    rebuild(self, &out);
}

/* -[NSIndexSet initWithCoder:] reads every archived range from offset 0 of "NSRangeData" (and only
 * count/2 of them), so a decoded multi-range set holds just its first range; it also inserts through
 * the buggy path. compat2 decodes Darling's own format (NSUInteger location/length pairs) itself and
 * leaves anything else (single ranges, other formats) to Darling. */
typedef id (*MBXInitCoderIMP)(__attribute__((ns_consumed)) id, SEL, id) __attribute__((ns_returns_retained));
static IMP is_orig_initWithCoder;
static id is_initWithCoder(__attribute__((ns_consumed)) id self, SEL _cmd, id coder) __attribute__((ns_returns_retained));
static id is_initWithCoder(__attribute__((ns_consumed)) id self, SEL _cmd, id coder) {
    if ([coder allowsKeyedCoding]) {
        int64_t count = [coder decodeInt64ForKey:@"NSRangeCount"];
        NSData *d = count > 1 ? [coder decodeObjectForKey:@"NSRangeData"] : nil;
        if (count > 1 && [d isKindOfClass:[NSData class]] && d.length == (NSUInteger)count * 2 * sizeof(NSUInteger)) {
            self = [self init];
            if (self) {
                const NSUInteger *p = d.bytes;
                RangeVec v = {0};
                for (int64_t i = 0; i < count; i++) rv_push(&v, NSMakeRange(p[2 * i], p[2 * i + 1]));
                rebuild(self, &v); /* NSMutableIndexSet's IMPs work on the storage both classes share */
            }
            return self;
        }
    }
    return ((MBXInitCoderIMP)is_orig_initWithCoder)(self, _cmd, coder);
}

static BOOL indexset_buggy(void) {
    NSMutableIndexSet *s = [NSMutableIndexSet indexSet];
    [s addIndex:0]; [s addIndex:2]; [s addIndex:3]; [s addIndex:7]; [s addIndex:5];
    __block NSUInteger last = 0; __block BOOL ordered = YES, first = YES;
    [s enumerateRangesUsingBlock:^(NSRange r, BOOL *stop) {
        if (!first && r.location <= last) ordered = NO;
        last = NSMaxRange(r); first = NO;
    }];
    return !ordered || s.lastIndex != 7 || s.firstIndex != 0 || s.count != 5 || ![s containsIndex:3] || [s containsIndex:4];
}

static void install_indexset(void) {
    if (!getenv("MACBOX_COMPAT2_FORCE") && !indexset_buggy()) { MBX_LOG("indexset: Darling is correct"); return; }
    Class c = [NSMutableIndexSet class];
    is_orig_removeAll = method_getImplementation(class_getInstanceMethod(c, @selector(removeAllIndexes)));
    is_orig_addRange = method_getImplementation(class_getInstanceMethod(c, @selector(addIndexesInRange:)));
    if (!is_orig_removeAll || !is_orig_addRange) return;
    mbx_replace(c, NO, @selector(addIndexesInRange:), (IMP)is_addRange, NULL);
    mbx_replace(c, NO, @selector(addIndex:), (IMP)is_addIndex, NULL);
    mbx_replace(c, NO, @selector(addIndexes:), (IMP)is_addIndexes, NULL);
    mbx_replace(c, NO, @selector(removeIndexesInRange:), (IMP)is_removeRange, NULL);
    mbx_replace(c, NO, @selector(removeIndex:), (IMP)is_removeIndex, NULL);
    mbx_replace(c, NO, @selector(removeIndexes:), (IMP)is_removeIndexes, NULL);
    mbx_replace(c, NO, @selector(shiftIndexesStartingAtIndex:by:), (IMP)is_shift, "v@:Qq");
    Method m = class_getInstanceMethod([NSIndexSet class], @selector(initWithCoder:));
    if (m) {
        is_orig_initWithCoder = method_getImplementation(m);
        mbx_replace([NSIndexSet class], NO, @selector(initWithCoder:), (IMP)is_initWithCoder, NULL);
    }
}

/* ------------------------------------------------------------------------------------------ */
#pragma mark NSString line/paragraph enumeration and common prefix

enum { kByLines = 0, kByParagraphs = 1, kByComposed = 2, kReverse = 1 << 8, kNoSubstring = 1 << 9 };
typedef void (^MBXSubstringBlock)(NSString *, NSRange, NSRange, BOOL *);
static IMP str_orig_enumerate;

/* Length of the terminator starting at i (0 if none). */
static NSUInteger terminator_at(NSString *s, NSUInteger i, NSUInteger end, BOOL paragraphs) {
    unichar c = [s characterAtIndex:i];
    if (c == '\r') return (i + 1 < end && [s characterAtIndex:i + 1] == '\n') ? 2 : 1;
    if (c == '\n' || c == 0x2029) return 1;
    if (!paragraphs && (c == 0x2028 || c == 0x0085)) return 1;
    return 0;
}

static void str_enumerate(NSString *self, SEL _cmd, NSRange range, NSStringEnumerationOptions opts, MBXSubstringBlock block) {
    NSUInteger kind = opts & 0xFF;
    if (kind != kByLines && kind != kByParagraphs && kind != kByComposed) {
        ((void (*)(id, SEL, NSRange, NSStringEnumerationOptions, MBXSubstringBlock))str_orig_enumerate)(self, _cmd, range, opts, block);
        return;
    }
    if (!block) return;
    if (NSMaxRange(range) > self.length)
        [NSException raise:NSRangeException format:@"-[NSString enumerateSubstringsInRange:options:usingBlock:]: Range {%lu, %lu} out of bounds; string length %lu",
                                                   (unsigned long)range.location, (unsigned long)range.length, (unsigned long)self.length];
    /* collect (substringRange, enclosingRange) pairs, then deliver forwards or backwards */
    NSMutableArray<NSValue *> *subs = [NSMutableArray array], *encs = [NSMutableArray array];
    NSUInteger end = NSMaxRange(range), i = range.location;
    while (i < end) {
        if (kind == kByComposed) {
            NSRange r = [self rangeOfComposedCharacterSequenceAtIndex:i];
            if (NSMaxRange(r) > end) r.length = end - r.location;
            if (r.location < i) { r.length -= i - r.location; r.location = i; }
            if (!r.length) r = NSMakeRange(i, 1);
            [subs addObject:[NSValue valueWithRange:r]];
            [encs addObject:[NSValue valueWithRange:r]];
            i = NSMaxRange(r);
            continue;
        }
        NSUInteger j = i, t = 0;
        while (j < end && !(t = terminator_at(self, j, end, kind == kByParagraphs))) j++;
        NSUInteger encEnd = j + t;
        [subs addObject:[NSValue valueWithRange:NSMakeRange(i, j - i)]];
        [encs addObject:[NSValue valueWithRange:NSMakeRange(i, encEnd - i)]];
        i = encEnd;
    }
    BOOL stop = NO;
    NSUInteger n = subs.count;
    for (NSUInteger k = 0; k < n && !stop; k++) {
        NSUInteger idx = (opts & kReverse) ? n - 1 - k : k;
        NSRange sr = subs[idx].rangeValue, er = encs[idx].rangeValue;
        @autoreleasepool {
            NSString *sub = (opts & kNoSubstring) ? nil : [self substringWithRange:sr];
            block(sub, sr, er, &stop);
        }
    }
}

static void str_enumerateLines(NSString *self, SEL _cmd, void (^block)(NSString *, BOOL *)) {
    if (!block) return;
    str_enumerate(self, @selector(enumerateSubstringsInRange:options:usingBlock:), NSMakeRange(0, self.length), kByLines,
                  ^(NSString *sub, NSRange sr, NSRange er, BOOL *stop) { block(sub, stop); });
}

static NSString *str_commonPrefix(NSString *self, SEL _cmd, NSString *other, NSStringCompareOptions mask) {
    NSUInteger la = self.length, lb = other.length, i = 0, j = 0;
    NSStringCompareOptions cmp = mask & (NSCaseInsensitiveSearch | NSLiteralSearch | NSDiacriticInsensitiveSearch);
    while (i < la && j < lb) {
        NSRange ra = (mask & NSLiteralSearch) ? NSMakeRange(i, 1) : [self rangeOfComposedCharacterSequenceAtIndex:i];
        NSRange rb = (mask & NSLiteralSearch) ? NSMakeRange(j, 1) : [other rangeOfComposedCharacterSequenceAtIndex:j];
        NSString *a = [self substringWithRange:ra], *b = [other substringWithRange:rb];
        if ([a compare:b options:cmp] != NSOrderedSame) break;
        i = NSMaxRange(ra);
        j = NSMaxRange(rb);
    }
    return [self substringToIndex:i];
}

static void install_strings(void) {
    Class c = [NSString class];
    __block NSUInteger calls = 0;
    [@"ab\ncd" enumerateLinesUsingBlock:^(NSString *l, BOOL *stop) { calls++; }];
    if (getenv("MACBOX_COMPAT2_FORCE") || calls != 2) {
        str_orig_enumerate = method_getImplementation(class_getInstanceMethod(c, @selector(enumerateSubstringsInRange:options:usingBlock:)));
        if (str_orig_enumerate) {
            mbx_replace(c, NO, @selector(enumerateSubstringsInRange:options:usingBlock:), (IMP)str_enumerate, NULL);
            mbx_replace(c, NO, @selector(enumerateLinesUsingBlock:), (IMP)str_enumerateLines, NULL);
        }
    } else MBX_LOG("lines: Darling is correct");
    NSString *p = [@"abcdef" commonPrefixWithString:@"abcxyz" options:0];
    if (getenv("MACBOX_COMPAT2_FORCE") || ![p isEqualToString:@"abc"])
        mbx_replace(c, NO, @selector(commonPrefixWithString:options:), (IMP)str_commonPrefix, NULL);
    else MBX_LOG("prefix: Darling is correct");
}

/* ------------------------------------------------------------------------------------------ */
#pragma mark NSJSONSerialization writer

enum { kJSONPretty = 1, kJSONSorted = 2, kJSONFragments = 4, kJSONNoSlashEscape = 8 };

static BOOL json_is_bool(id n) {
    return (__bridge const void *)n == kCFBooleanTrue || (__bridge const void *)n == kCFBooleanFalse;
}

static void json_raise(NSString *fmt, ...) NS_FORMAT_FUNCTION(1, 2);
static void json_raise(NSString *fmt, ...) {
    va_list ap;
    va_start(ap, fmt);
    NSString *msg = [[NSString alloc] initWithFormat:fmt arguments:ap];
    va_end(ap);
    [[NSException exceptionWithName:NSInvalidArgumentException reason:msg userInfo:nil] raise];
}

static void json_number(NSMutableData *out, NSNumber *n) {
    const char *t = n.objCType;
    char buf[64];
    if (json_is_bool(n)) { [out appendBytes:(n.boolValue ? "true" : "false") length:n.boolValue ? 4 : 5]; return; }
    Class dec = NSClassFromString(@"NSDecimalNumber");
    if (![n isKindOfClass:[NSNumber class]] || (dec && [n isKindOfClass:dec])) {
        NSString *d = n.description;
        if ([d isEqualToString:@"NaN"]) json_raise(@"Invalid number value (NaN) in JSON write");
        [out appendData:[d dataUsingEncoding:NSUTF8StringEncoding]];
        return;
    }
    if (*t == 'f' || *t == 'd') {
        double d = n.doubleValue;
        if (isnan(d)) json_raise(@"Invalid number value (NaN) in JSON write");
        if (isinf(d)) json_raise(@"Invalid number value (infinite) in JSON write");
        snprintf(buf, sizeof buf, "%.17g", d); /* macOS writes every double with 17 significant digits */
    } else if (*t == 'Q' || *t == 'L' || *t == 'I' || *t == 'S' || *t == 'C') {
        snprintf(buf, sizeof buf, "%llu", n.unsignedLongLongValue);
    } else {
        snprintf(buf, sizeof buf, "%lld", n.longLongValue);
    }
    [out appendBytes:buf length:strlen(buf)];
}

static void json_string(NSMutableData *out, NSString *s, NSJSONWritingOptions opts) {
    NSUInteger n = s.length;
    unichar stackbuf[256];
    unichar *u = n <= 256 ? stackbuf : malloc(n * sizeof(unichar));
    [s getCharacters:u range:NSMakeRange(0, n)];
    NSMutableString *esc = [NSMutableString stringWithCapacity:n + 2];
    [esc appendString:@"\""];
    NSUInteger runStart = 0;
    for (NSUInteger i = 0; i < n; i++) {
        unichar c = u[i];
        const char *rep = NULL;
        char hex[8];
        switch (c) {
        case '"': rep = "\\\""; break;
        case '\\': rep = "\\\\"; break;
        case '/': if (!(opts & kJSONNoSlashEscape)) rep = "\\/"; break;
        case '\b': rep = "\\b"; break;
        case '\f': rep = "\\f"; break;
        case '\n': rep = "\\n"; break;
        case '\r': rep = "\\r"; break;
        case '\t': rep = "\\t"; break;
        default:
            if (c < 0x20) { snprintf(hex, sizeof hex, "\\u%04x", c); rep = hex; }
        }
        if (rep) {
            if (i > runStart) [esc appendString:[NSString stringWithCharacters:u + runStart length:i - runStart]];
            [esc appendString:@(rep)];
            runStart = i + 1;
        }
    }
    if (n > runStart) [esc appendString:[NSString stringWithCharacters:u + runStart length:n - runStart]];
    [esc appendString:@"\""];
    if (u != stackbuf) free(u);
    [out appendData:[esc dataUsingEncoding:NSUTF8StringEncoding]];
}

static void json_indent(NSMutableData *out, NSUInteger depth) {
    static const char spaces[] = "                                                                ";
    NSUInteger n = depth * 2;
    while (n) { NSUInteger k = n > 64 ? 64 : n; [out appendBytes:spaces length:k]; n -= k; }
}

static void json_value(NSMutableData *out, id obj, NSJSONWritingOptions opts, NSUInteger depth);

static void json_container_close(NSMutableData *out, char close, BOOL empty, NSJSONWritingOptions opts, NSUInteger depth) {
    if (opts & kJSONPretty) {
        [out appendBytes:"\n" length:1];
        if (empty) [out appendBytes:"\n" length:1];
        json_indent(out, depth);
    }
    [out appendBytes:&close length:1];
}

static void json_value(NSMutableData *out, id obj, NSJSONWritingOptions opts, NSUInteger depth) {
    BOOL pretty = (opts & kJSONPretty) != 0;
    if ([obj isKindOfClass:[NSString class]]) { json_string(out, obj, opts); return; }
    if ([obj isKindOfClass:[NSNumber class]]) { json_number(out, obj); return; }
    if (obj == [NSNull null]) { [out appendBytes:"null" length:4]; return; }
    if ([obj isKindOfClass:[NSArray class]]) {
        [out appendBytes:"[" length:1];
        NSUInteger i = 0;
        for (id v in obj) {
            if (i++) [out appendBytes:"," length:1];
            if (pretty) { [out appendBytes:"\n" length:1]; json_indent(out, depth + 1); }
            json_value(out, v, opts, depth + 1);
        }
        json_container_close(out, ']', i == 0, opts, depth);
        return;
    }
    if ([obj isKindOfClass:[NSDictionary class]]) {
        NSDictionary *d = obj;
        NSArray *keys = d.allKeys;
        for (id k in keys)
            if (![k isKindOfClass:[NSString class]]) json_raise(@"Invalid (non-string) key in JSON dictionary");
        if (opts & kJSONSorted) /* macOS order: "9" < "10" < "alpha" < "Beta" */
            keys = [keys sortedArrayUsingComparator:^NSComparisonResult(NSString *a, NSString *b) {
                return [a compare:b options:NSCaseInsensitiveSearch | NSNumericSearch | NSWidthInsensitiveSearch | NSForcedOrderingSearch];
            }];
        [out appendBytes:"{" length:1];
        NSUInteger i = 0;
        for (NSString *k in keys) {
            if (i++) [out appendBytes:"," length:1];
            if (pretty) { [out appendBytes:"\n" length:1]; json_indent(out, depth + 1); }
            json_string(out, k, opts);
            if (pretty) [out appendBytes:" : " length:3];
            else [out appendBytes:":" length:1];
            json_value(out, d[k], opts, depth + 1);
        }
        json_container_close(out, '}', i == 0, opts, depth);
        return;
    }
    json_raise(@"Invalid type in JSON write (%@)", NSStringFromClass([obj class]));
}

static NSData *json_write(id obj, NSJSONWritingOptions opts) {
    if (!obj) json_raise(@"*** +[NSJSONSerialization dataWithJSONObject:options:error:]: value parameter is nil");
    if (!(opts & kJSONFragments) && ![obj isKindOfClass:[NSArray class]] && ![obj isKindOfClass:[NSDictionary class]])
        json_raise(@"*** +[NSJSONSerialization dataWithJSONObject:options:error:]: Invalid top-level type in JSON write");
    NSMutableData *out = [NSMutableData data];
    json_value(out, obj, opts, 0);
    return out;
}

static BOOL json_valid(id o, BOOL top) {
    if (top && !([o isKindOfClass:[NSArray class]] || [o isKindOfClass:[NSDictionary class]])) return NO;
    if ([o isKindOfClass:[NSString class]] || o == [NSNull null]) return YES;
    if ([o isKindOfClass:[NSNumber class]]) {
        if (json_is_bool(o)) return YES;
        double d = [o doubleValue];
        return !isnan(d) && !isinf(d);
    }
    if ([o isKindOfClass:[NSArray class]]) {
        for (id v in o) if (!json_valid(v, NO)) return NO;
        return YES;
    }
    if ([o isKindOfClass:[NSDictionary class]]) {
        for (id k in o) if (![k isKindOfClass:[NSString class]] || !json_valid(o[k], NO)) return NO;
        return YES;
    }
    return NO;
}

static NSData *json_dataWith(Class self, SEL _cmd, id obj, NSJSONWritingOptions opts, NSError **err) {
    if (err) *err = nil;
    return json_write(obj, opts);
}
static NSInteger json_writeToStream(Class self, SEL _cmd, id obj, id stream, NSJSONWritingOptions opts, NSError **err) {
    NSData *d = json_write(obj, opts);
    const uint8_t *p = d.bytes;
    NSUInteger left = d.length, done = 0;
    while (left) {
        NSInteger w = [stream write:p + done maxLength:left];
        if (w <= 0) {
            if (err) *err = [stream streamError] ?: [NSError errorWithDomain:NSCocoaErrorDomain code:512 userInfo:nil];
            return 0;
        }
        done += (NSUInteger)w; left -= (NSUInteger)w;
    }
    return (NSInteger)done;
}
static BOOL json_isValid(Class self, SEL _cmd, id obj) { return json_valid(obj, YES); }

static void install_json(void) {
    Class c = [NSJSONSerialization class];
    NSData *d = nil;
    @try {
        d = [NSJSONSerialization dataWithJSONObject:@{ @"b" : @1, @"a" : @"x\ny" } options:kJSONSorted error:nil];
    } @catch (id e) {
    }
    NSString *s = d ? [[NSString alloc] initWithData:d encoding:NSUTF8StringEncoding] : nil;
    if (!getenv("MACBOX_COMPAT2_FORCE") && [s isEqualToString:@"{\"a\":\"x\\ny\",\"b\":1}"]) { MBX_LOG("json: Darling is correct"); return; }
    mbx_replace(c, YES, @selector(dataWithJSONObject:options:error:), (IMP)json_dataWith, NULL);
    mbx_replace(c, YES, @selector(writeJSONObject:toStream:options:error:), (IMP)json_writeToStream, NULL);
    mbx_replace(c, YES, @selector(isValidJSONObject:), (IMP)json_isValid, NULL);
}

/* ------------------------------------------------------------------------------------------ */
#pragma mark NSCalendar identifiers

static const struct { const char *symbol, *value; } kCalendarIDs[] = {
    {"NSCalendarIdentifierGregorian", "gregorian"},
    {"NSCalendarIdentifierBuddhist", "buddhist"},
    {"NSCalendarIdentifierChinese", "chinese"},
    {"NSCalendarIdentifierCoptic", "coptic"},
    {"NSCalendarIdentifierEthiopicAmeteMihret", "ethiopic"},
    {"NSCalendarIdentifierEthiopicAmeteAlem", "ethiopic-amete-alem"},
    {"NSCalendarIdentifierHebrew", "hebrew"},
    {"NSCalendarIdentifierISO8601", "iso8601"},
    {"NSCalendarIdentifierIndian", "indian"},
    {"NSCalendarIdentifierIslamic", "islamic"},
    {"NSCalendarIdentifierIslamicCivil", "islamic-civil"},
    {"NSCalendarIdentifierJapanese", "japanese"},
    {"NSCalendarIdentifierPersian", "persian"},
    {"NSCalendarIdentifierRepublicOfChina", "roc"},
    {"NSCalendarIdentifierIslamicTabular", "islamic-tbla"},
    {"NSCalendarIdentifierIslamicUmmAlQura", "islamic-umalqura"},
};

static NSString *calendar_fixed_id(NSString *ident) {
    if (![ident hasPrefix:@"NSCalendarIdentifier"]) return ident;
    for (unsigned i = 0; i < sizeof kCalendarIDs / sizeof *kCalendarIDs; i++)
        if ([ident isEqualToString:@(kCalendarIDs[i].symbol)]) return @(kCalendarIDs[i].value);
    return ident;
}

/* Darling's -[__NSCFCalendar initWithCalendarIdentifier:] crashes for every valid identifier (it was
 * only reachable before because the constants were wrong); CFCalendarCreateWithIdentifier works. The
 * receiver is the placeholder from +alloc; it is neither retained nor released (it is not a usable CF
 * object; even a retain crashes), hence __unsafe_unretained. */
extern const void *CFCalendarCreateWithIdentifier(const void *allocator, const void *identifier);
static id cal_init(__unsafe_unretained id self, SEL _cmd, NSString *ident) __attribute__((ns_returns_retained));
static id cal_init(__unsafe_unretained id self, SEL _cmd, NSString *ident) {
    if (!ident) return nil;
    const void *c = CFCalendarCreateWithIdentifier(NULL, (__bridge const void *)calendar_fixed_id(ident));
    return c ? (__bridge_transfer id)c : nil;
}
static id cal_with_identifier(Class self, SEL _cmd, NSString *ident) {
    if (!ident) return nil;
    const void *c = CFCalendarCreateWithIdentifier(NULL, (__bridge const void *)calendar_fixed_id(ident));
    return c ? (__bridge_transfer id)c : nil;
}

static void install_calendar(void) {
    int fixed = 0;
    long page = getpagesize();
    for (unsigned i = 0; i < sizeof kCalendarIDs / sizeof *kCalendarIDs; i++) {
        NSString *__unsafe_unretained *slot = (NSString *__unsafe_unretained *)dlsym(MBX_RTLD_DEFAULT, kCalendarIDs[i].symbol);
        if (!slot || !*slot) continue;
        if (![*slot isEqualToString:@(kCalendarIDs[i].symbol)]) continue; /* already a proper identifier */
        /* the new strings live for the whole process, like the constant strings they replace */
        static NSMutableArray *keep;
        if (!keep) keep = [NSMutableArray array];
        NSString *value = @(kCalendarIDs[i].value);
        [keep addObject:value];
        void *pageStart = (void *)((uintptr_t)slot & ~(uintptr_t)(page - 1));
        mprotect(pageStart, (size_t)page * 2, MBX_PROT_READ | MBX_PROT_WRITE); /* __DATA is normally writable already */
        *slot = value;
        fixed++;
    }
    if (fixed) MBX_LOG("calendar: constants fixed");
    Class cf = objc_getClass("__NSCFCalendar"), ns = objc_getClass("NSCalendar");
    if (cf && class_getInstanceMethod(cf, @selector(initWithCalendarIdentifier:)))
        mbx_replace(cf, NO, @selector(initWithCalendarIdentifier:), (IMP)cal_init, NULL);
    if (ns) mbx_add(ns, YES, @selector(calendarWithIdentifier:), (IMP)cal_with_identifier, "@@:@");
}

/* ------------------------------------------------------------------------------------------ */
#pragma mark NSFileManager

static NSError *cocoa_file_error(NSInteger code, NSString *path, int posix, NSURL *url) {
    NSMutableDictionary *ui = [NSMutableDictionary dictionary];
    if (path) ui[@"NSFilePath"] = path;
    if (url) ui[@"NSURL"] = url;
    if (posix) ui[@"NSUnderlyingError"] = [NSError errorWithDomain:NSPOSIXErrorDomain code:posix userInfo:nil];
    return [NSError errorWithDomain:NSCocoaErrorDomain code:code userInfo:ui];
}

static BOOL fm_is_dir_nofollow(NSString *path) {
    struct stat st;
    return lstat(path.fileSystemRepresentation, &st) == 0 && (st.st_mode & S_IFMT) == S_IFDIR;
}

static void fm_walk(NSFileManager *fm, NSString *root, NSString *rel, NSMutableArray *out) {
    NSString *dir = rel.length ? [root stringByAppendingPathComponent:rel] : root;
    NSArray *names = [fm contentsOfDirectoryAtPath:dir error:nil];
    for (NSString *n in names) {
        NSString *r = rel.length ? [rel stringByAppendingPathComponent:n] : n;
        [out addObject:r];
        if (fm_is_dir_nofollow([root stringByAppendingPathComponent:r])) fm_walk(fm, root, r, out);
    }
}

static NSArray *fm_subpaths_error(NSFileManager *self, SEL _cmd, NSString *path, NSError **err) {
    if (err) *err = nil;
    struct stat st;
    if (!path || stat(path.fileSystemRepresentation, &st) != 0) {
        int e = path ? errno : ENOENT;
        if (err) *err = cocoa_file_error(e == ENOENT ? 260 /* NSFileReadNoSuchFileError */ : (e == EACCES || e == EPERM) ? 257 : 256, path, e, nil);
        return nil;
    }
    if ((st.st_mode & S_IFMT) != S_IFDIR) {
        if (err) *err = cocoa_file_error(256 /* NSFileReadUnknownError */, path, ENOTDIR, nil);
        return nil;
    }
    NSMutableArray *out = [NSMutableArray array];
    fm_walk(self, path, @"", out);
    return out;
}
static NSArray *fm_subpaths(NSFileManager *self, SEL _cmd, NSString *path) { return fm_subpaths_error(self, _cmd, path, NULL); }

static IMP fm_orig_remove_path, fm_orig_remove_url;
static NSError *fm_map_remove_error(NSError *e, NSString *path, NSURL *url) {
    if (![e.domain isEqualToString:NSPOSIXErrorDomain]) return e;
    int posix = (int)e.code;
    NSInteger code;
    switch (posix) {
    case ENOENT: code = 4; break;          /* NSFileNoSuchFileError */
    case EPERM: case EACCES: code = 513; break; /* NSFileWriteNoPermissionError */
    case EROFS: code = 642; break;         /* NSFileWriteVolumeReadOnlyError */
    case ENOSPC: code = 640; break;        /* NSFileWriteOutOfSpaceError */
    default: code = 512; break;            /* NSFileWriteUnknownError */
    }
    NSError *mapped = cocoa_file_error(code, path ?: url.path, posix, url);
    NSMutableDictionary *ui = [mapped.userInfo mutableCopy];
    ui[@"NSUserStringVariant"] = @[ @"Remove" ];
    return [NSError errorWithDomain:NSCocoaErrorDomain code:code userInfo:ui];
}
static BOOL fm_remove_path(NSFileManager *self, SEL _cmd, NSString *path, NSError **err) {
    NSError *__autoreleasing e = nil;
    BOOL ok = ((BOOL(*)(id, SEL, NSString *, NSError **))fm_orig_remove_path)(self, _cmd, path, &e);
    if (!ok && err) *err = fm_map_remove_error(e, path, nil);
    return ok;
}
static BOOL fm_remove_url(NSFileManager *self, SEL _cmd, NSURL *url, NSError **err) {
    NSError *__autoreleasing e = nil;
    BOOL ok = ((BOOL(*)(id, SEL, NSURL *, NSError **))fm_orig_remove_url)(self, _cmd, url, &e);
    if (!ok && err) *err = fm_map_remove_error(e, nil, url);
    return ok;
}

static void install_filemanager(void) {
    Class c = [NSFileManager class];
    NSFileManager *fm = [NSFileManager defaultManager];
    BOOL force = getenv("MACBOX_COMPAT2_FORCE") != NULL;
    /* probe: a missing path gives the error domain without touching the disk */
    NSString *missing = [NSTemporaryDirectory() stringByAppendingPathComponent:[NSString stringWithFormat:@"mbx-compat2-missing-%d", getpid()]];
    NSError *__autoreleasing e = nil;
    [fm removeItemAtPath:missing error:&e];
    if (force || [e.domain isEqualToString:NSPOSIXErrorDomain]) {
        fm_orig_remove_path = method_getImplementation(class_getInstanceMethod(c, @selector(removeItemAtPath:error:)));
        fm_orig_remove_url = method_getImplementation(class_getInstanceMethod(c, @selector(removeItemAtURL:error:)));
        if (fm_orig_remove_path) mbx_replace(c, NO, @selector(removeItemAtPath:error:), (IMP)fm_remove_path, NULL);
        if (fm_orig_remove_url) mbx_replace(c, NO, @selector(removeItemAtURL:error:), (IMP)fm_remove_url, NULL);
    } else MBX_LOG("remove: Darling is correct");
    /* probe: a two-level tree */
    NSString *root = [NSTemporaryDirectory() stringByAppendingPathComponent:[NSString stringWithFormat:@"mbx-compat2-probe-%d", getpid()]];
    BOOL buggy = force;
    if (!buggy && [fm createDirectoryAtPath:[root stringByAppendingPathComponent:@"d"] withIntermediateDirectories:YES attributes:nil error:nil]) {
        [[NSData data] writeToFile:[root stringByAppendingPathComponent:@"d/f"] atomically:NO];
        NSArray *sub = [fm subpathsOfDirectoryAtPath:root error:nil];
        buggy = ![sub containsObject:@"d/f"];
        [fm removeItemAtPath:root error:nil];
    }
    if (buggy) {
        mbx_replace(c, NO, @selector(subpathsOfDirectoryAtPath:error:), (IMP)fm_subpaths_error, NULL);
        mbx_replace(c, NO, @selector(subpathsAtPath:), (IMP)fm_subpaths, NULL);
    } else MBX_LOG("subpaths: Darling is correct");
}

/* ------------------------------------------------------------------------------------------ */

void mbx_install_foundation_fixes(void) {
    if (!mbx_disabled("indexset")) install_indexset();
    if (!mbx_disabled("strings")) install_strings();
    if (!mbx_disabled("json")) install_json();
    if (!mbx_disabled("calendar")) install_calendar();
    if (!mbx_disabled("filemanager")) install_filemanager();
}
