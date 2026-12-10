// foundation_fixes_test.m - regression test for the Darling Foundation bugs compat2 fixes.
// Prints observations only (no pass/fail logic): build it natively on macOS to get the expected
// output (foundation_fixes_test.expected), build it with mac-cc and run it under Darling with and
// without libMacboxCompat2.dylib, and diff. Deterministic: no dates, no paths, sorted listings.
// SPDX-License-Identifier: MIT OR Apache-2.0
#import <Foundation/Foundation.h>
#include <stdio.h>
#include <unistd.h>

#if !__has_include(<Foundation/NSURLSession.h>)
/* clean-room SDK: declare the API used here that it does not declare yet (Darling has all of it) */
@interface NSIndexSet (Compat2Test)
- (void)enumerateRangesUsingBlock:(void (^)(NSRange range, BOOL *stop))block;
- (NSUInteger)countOfIndexesInRange:(NSRange)range;
@end
@interface NSFileManager (Compat2Test)
- (NSArray *)subpathsAtPath:(NSString *)path;
- (NSArray *)subpathsOfDirectoryAtPath:(NSString *)path error:(NSError **)error;
@end
@interface NSArray (Compat2Test)
- (NSArray *)objectsAtIndexes:(NSIndexSet *)indexes;
@end
FOUNDATION_EXPORT NSString *const NSCalendarIdentifierISO8601;
FOUNDATION_EXPORT NSString *const NSCalendarIdentifierBuddhist;
FOUNDATION_EXPORT NSString *const NSCalendarIdentifierHebrew;
#endif
#define JSON_NO_SLASH_ESCAPE ((NSJSONWritingOptions)8) /* NSJSONWritingWithoutEscapingSlashes */

static void out(NSString *s) { printf("%s\n", s.UTF8String); }
static NSString *ranges(NSIndexSet *s) {
    NSMutableArray *a = [NSMutableArray array];
    [s enumerateRangesUsingBlock:^(NSRange r, BOOL *stop) { [a addObject:[NSString stringWithFormat:@"%lu+%lu", (unsigned long)r.location, (unsigned long)r.length]]; }];
    return [a componentsJoinedByString:@" "];
}
static NSString *idx(NSUInteger i) { return i == NSNotFound ? @"NotFound" : [NSString stringWithFormat:@"%lu", (unsigned long)i]; }
static void dumpSet(NSString *label, NSIndexSet *s) {
    out([NSString stringWithFormat:@"indexset %@: count=%lu first=%@ last=%@ ranges=[%@] has3=%d has4=%d", label, (unsigned long)s.count,
                                   idx(s.firstIndex), idx(s.lastIndex), ranges(s), [s containsIndex:3], [s containsIndex:4]]);
}
static NSString *esc(NSString *s) {
    if (!s) return @"(nil)";
    NSMutableString *m = [NSMutableString string];
    for (NSUInteger i = 0; i < s.length; i++) {
        unichar c = [s characterAtIndex:i];
        if (c == '\n') [m appendString:@"\\n"];
        else if (c == '\r') [m appendString:@"\\r"];
        else if (c < 0x20 || c > 0x7e) [m appendFormat:@"\\u%04x", c];
        else [m appendFormat:@"%C", c];
    }
    return m;
}
static void lines(NSString *label, NSString *s, NSStringEnumerationOptions opts) {
    NSMutableArray *a = [NSMutableArray array];
    [s enumerateSubstringsInRange:NSMakeRange(0, s.length) options:opts usingBlock:^(NSString *sub, NSRange r, NSRange e, BOOL *stop) {
        [a addObject:[NSString stringWithFormat:@"'%@'%lu+%lu/%lu+%lu", esc(sub), (unsigned long)r.location, (unsigned long)r.length,
                                                (unsigned long)e.location, (unsigned long)e.length]];
    }];
    out([NSString stringWithFormat:@"substrings %@: %@", label, [a componentsJoinedByString:@" "]]);
}
static void json(NSString *label, id obj, NSJSONWritingOptions opts) {
    NSString *s;
    @try {
        NSError *e = nil;
        NSData *d = [NSJSONSerialization dataWithJSONObject:obj options:opts error:&e];
        s = d ? esc([[NSString alloc] initWithData:d encoding:NSUTF8StringEncoding]) : [NSString stringWithFormat:@"nil error=%ld", (long)e.code];
    } @catch (NSException *x) {
        s = [NSString stringWithFormat:@"exception %@", x.name];
    }
    out([NSString stringWithFormat:@"json %@: %@", label, s]);
}

int main(void) {
    setvbuf(stdout, NULL, _IOLBF, 0);
    @autoreleasepool {
        // --- NSMutableIndexSet with several ranges
        NSMutableIndexSet *s = [NSMutableIndexSet indexSet];
        [s addIndex:0]; [s addIndex:2]; [s addIndex:3];
        dumpSet(@"0,2,3", s);
        [s addIndex:7]; [s addIndex:5]; [s addIndex:6]; [s addIndex:1];
        dumpSet(@"+7,5,6,1", s);
        [s addIndexesInRange:NSMakeRange(10, 5)]; [s addIndexesInRange:NSMakeRange(20, 2)]; [s addIndexesInRange:NSMakeRange(12, 9)];
        dumpSet(@"+10..14,20..21,12..20", s);
        [s removeIndex:3]; [s removeIndexesInRange:NSMakeRange(11, 3)];
        dumpSet(@"-3,-11..13", s);
        NSMutableIndexSet *o = [NSMutableIndexSet indexSetWithIndex:40];
        [o addIndex:30]; [o addIndex:31]; [o addIndex:42];
        [s addIndexes:o];
        dumpSet(@"+{30,31,40,42}", s);
        [s removeIndexes:[NSIndexSet indexSetWithIndexesInRange:NSMakeRange(0, 8)]];
        dumpSet(@"-0..7", s);
        [s shiftIndexesStartingAtIndex:20 by:3];
        dumpSet(@"shift(20,+3)", s);
        [s shiftIndexesStartingAtIndex:30 by:-2];
        dumpSet(@"shift(30,-2)", s);
        NSMutableIndexSet *rev = [NSMutableIndexSet indexSet];
        for (NSInteger i = 9; i >= 0; i -= 2) [rev addIndex:(NSUInteger)i];
        dumpSet(@"9,7,5,3,1", rev);
        out([NSString stringWithFormat:@"indexset gt(3)=%@ lt(3)=%@ countInRange(0,6)=%lu", idx([rev indexGreaterThanIndex:3]),
                                       idx([rev indexLessThanIndex:3]), (unsigned long)[rev countOfIndexesInRange:NSMakeRange(0, 6)]]);
        NSMutableArray *enumerated = [NSMutableArray array];
        [rev enumerateIndexesUsingBlock:^(NSUInteger i, BOOL *stop) { [enumerated addObject:@(i)]; }];
        out([NSString stringWithFormat:@"indexset enumerate=%@", [enumerated componentsJoinedByString:@","]]);
        Class archiver = NSClassFromString(@"NSKeyedArchiver"), unarchiver = NSClassFromString(@"NSKeyedUnarchiver");
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Warc-performSelector-leaks"
        NSData *arch = [archiver performSelector:@selector(archivedDataWithRootObject:) withObject:rev];
        NSIndexSet *back = arch ? [unarchiver performSelector:@selector(unarchiveObjectWithData:) withObject:arch] : nil;
#pragma clang diagnostic pop
        dumpSet(@"archived 9,7,5,3,1", back);
        NSIndexSet *passing = [rev indexesPassingTest:^BOOL(NSUInteger i, BOOL *stop) { return i != 5; }];
        dumpSet(@"indexesPassingTest(!=5)", passing);
        NSArray *letters = @[ @"a", @"b", @"c", @"d", @"e", @"f", @"g", @"h", @"i", @"j" ];
        out([NSString stringWithFormat:@"indexset objectsAtIndexes=%@", [[letters objectsAtIndexes:rev] componentsJoinedByString:@""]]);

        // --- NSString lines, paragraphs, composed characters, common prefix
        NSMutableArray *ls = [NSMutableArray array];
        [@"alpha\nbeta\r\ngamma\rdelta" enumerateLinesUsingBlock:^(NSString *l, BOOL *stop) { [ls addObject:l]; }];
        out([NSString stringWithFormat:@"lines: %lu [%@]", (unsigned long)ls.count, [ls componentsJoinedByString:@"|"]]);
        [ls removeAllObjects];
        [@"one\ntwo\n\nfour\n" enumerateLinesUsingBlock:^(NSString *l, BOOL *stop) { [ls addObject:l]; if ([l isEqualToString:@""]) *stop = YES; }];
        out([NSString stringWithFormat:@"lines-stop: %lu [%@]", (unsigned long)ls.count, [ls componentsJoinedByString:@"|"]]);
        [ls removeAllObjects];
        [@"" enumerateLinesUsingBlock:^(NSString *l, BOOL *stop) { [ls addObject:l]; }];
        out([NSString stringWithFormat:@"lines-empty: %lu", (unsigned long)ls.count]);
        lines(@"ByLines", @"a\nbb\r\nccc d", NSStringEnumerationByLines);
        lines(@"ByParagraphs", @"a\nbb cc d\n", NSStringEnumerationByParagraphs);
        lines(@"ByLines|Reverse", @"x\ny\nz", NSStringEnumerationByLines | NSStringEnumerationReverse);
        lines(@"ByComposed", @"aé\U0001F600z", NSStringEnumerationByComposedCharacterSequences);
        NSString *text = @"first line\nsecond line\nthird";
        NSMutableArray *sub = [NSMutableArray array];
        [text enumerateSubstringsInRange:NSMakeRange(3, 15) options:NSStringEnumerationByLines usingBlock:^(NSString *x, NSRange r, NSRange e, BOOL *stop) {
            [sub addObject:[NSString stringWithFormat:@"'%@'%lu+%lu", x, (unsigned long)r.location, (unsigned long)r.length]];
        }];
        out([NSString stringWithFormat:@"substrings range(3,15): %@", [sub componentsJoinedByString:@" "]]);
        out([NSString stringWithFormat:@"prefix: '%@' '%@' '%@' '%@' '%@'",
                                       [@"abcdef" commonPrefixWithString:@"abcxyz" options:0],
                                       [@"Hello" commonPrefixWithString:@"help" options:NSCaseInsensitiveSearch],
                                       [@"Hello" commonPrefixWithString:@"help" options:0],
                                       [@"same" commonPrefixWithString:@"same" options:NSLiteralSearch],
                                       [@"" commonPrefixWithString:@"x" options:0]]);

        // --- NSJSONSerialization writer
        NSDictionary *d = @{ @"zeta" : @1, @"alpha" : @[ @1, @2.5, @"x" ], @"Beta" : @{ @"k" : [NSNull null], @"b" : @YES }, @"10" : @"ten", @"9" : @NO };
        json(@"sorted", d, NSJSONWritingSortedKeys);
        json(@"sorted+pretty", d, NSJSONWritingSortedKeys | NSJSONWritingPrettyPrinted);
        json(@"empty-pretty", @{ @"a" : @[], @"b" : @{} }, NSJSONWritingSortedKeys | NSJSONWritingPrettyPrinted);
        json(@"empty", @[ @[], @{} ], 0);
        json(@"escapes", @[ @"q\"b\\s/n\nr\rt\tb\bf\fu\x01e\u00e9\u2028" ], 0);
        json(@"no-slash-escape", @[ @"a/b" ], JSON_NO_SLASH_ESCAPE);
        json(@"numbers", @[ @0, @-1, @42, @3.0, @0.1, @(1.0 / 3), @1e20, @1.5e-7, @123456789012345678LL, @(1.1f), @(UINT64_MAX), @YES ], 0);
        json(@"fragment", @"str", NSJSONWritingFragmentsAllowed);
        json(@"fragment-not-allowed", @"str", 0);
        json(@"nan", @[ @(__builtin_nan("")) ], 0);
        json(@"bad-key", @{ @1 : @"x" }, 0);
        out([NSString stringWithFormat:@"json valid: %d %d %d %d", [NSJSONSerialization isValidJSONObject:d],
                                       [NSJSONSerialization isValidJSONObject:@"x"], [NSJSONSerialization isValidJSONObject:@[ [NSDate date] ]],
                                       [NSJSONSerialization isValidJSONObject:@[ @(__builtin_inf()) ]]]);

        // --- NSCalendar identifiers
        out([NSString stringWithFormat:@"calendar ids: %@ %@ %@ %@", NSCalendarIdentifierGregorian, NSCalendarIdentifierISO8601,
                                       NSCalendarIdentifierBuddhist, NSCalendarIdentifierHebrew]);
        NSCalendar *g = [[NSCalendar alloc] initWithCalendarIdentifier:NSCalendarIdentifierGregorian];
        out([NSString stringWithFormat:@"calendar gregorian: %@ id=%@", g ? @"ok" : @"nil", g.calendarIdentifier]);
        NSCalendar *b = [[NSCalendar alloc] initWithCalendarIdentifier:NSCalendarIdentifierBuddhist];
        if (b) {
            b.timeZone = [NSTimeZone timeZoneForSecondsFromGMT:0];
            NSDate *date = [NSDate dateWithTimeIntervalSince1970:0];
            out([NSString stringWithFormat:@"calendar buddhist: id=%@ year(1970)=%ld", b.calendarIdentifier, (long)[b component:NSCalendarUnitYear fromDate:date]]);
        } else out(@"calendar buddhist: nil");

        // --- NSFileManager
        NSFileManager *fm = [NSFileManager defaultManager];
        NSString *root = [NSTemporaryDirectory() stringByAppendingPathComponent:[NSString stringWithFormat:@"compat2-fm-%d", getpid()]];
        [fm createDirectoryAtPath:[root stringByAppendingPathComponent:@"a/b"] withIntermediateDirectories:YES attributes:nil error:nil];
        [@"1" writeToFile:[root stringByAppendingPathComponent:@"top.txt"] atomically:NO encoding:NSUTF8StringEncoding error:nil];
        [@"2" writeToFile:[root stringByAppendingPathComponent:@"a/mid.txt"] atomically:NO encoding:NSUTF8StringEncoding error:nil];
        [@"3" writeToFile:[root stringByAppendingPathComponent:@"a/b/deep.txt"] atomically:NO encoding:NSUTF8StringEncoding error:nil];
        NSError *err = nil;
        NSArray *subpaths = [[fm subpathsOfDirectoryAtPath:root error:&err] sortedArrayUsingSelector:@selector(compare:)];
        out([NSString stringWithFormat:@"subpathsOfDirectoryAtPath: %@ error=%@", [subpaths componentsJoinedByString:@","], err ? @"yes" : @"nil"]);
        out([NSString stringWithFormat:@"subpathsAtPath: %@", [[[fm subpathsAtPath:root] sortedArrayUsingSelector:@selector(compare:)] componentsJoinedByString:@","]]);
        err = nil;
        NSArray *none = [fm subpathsOfDirectoryAtPath:[root stringByAppendingPathComponent:@"missing"] error:&err];
        out([NSString stringWithFormat:@"subpaths missing: result=%@ domain=%@ code=%ld", none ? @"array" : @"nil", err.domain, (long)err.code]);
        err = nil;
        BOOL ok = [fm removeItemAtPath:[root stringByAppendingPathComponent:@"nope"] error:&err];
        NSError *under = err.userInfo[NSUnderlyingErrorKey];
        out([NSString stringWithFormat:@"remove missing: ok=%d domain=%@ code=%ld underlying=%@/%ld path=%@", ok, err.domain, (long)err.code,
                                       under.domain, (long)under.code, [err.userInfo[NSFilePathErrorKey] lastPathComponent]]);
        err = nil;
        ok = [fm removeItemAtURL:[NSURL fileURLWithPath:[root stringByAppendingPathComponent:@"nope2"]] error:&err];
        out([NSString stringWithFormat:@"remove missing url: ok=%d domain=%@ code=%ld", ok, err.domain, (long)err.code]);
        err = nil;
        ok = [fm removeItemAtPath:root error:&err];
        out([NSString stringWithFormat:@"remove tree: ok=%d exists=%d", ok, [fm fileExistsAtPath:root]]);
    }
    return 0;
}
