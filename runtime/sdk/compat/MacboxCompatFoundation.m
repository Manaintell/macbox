/* macbox compat -- Foundation API that Darling's Foundation lacks, built on API it has.
 * SPDX-License-Identifier: MIT OR Apache-2.0
 * Written from scratch for macbox (clean room: no Apple or Darling code).
 * Every method here is declared in runtime/sdk/include and is absent from
 * Darling's binaries (runtime/sdk/verify_symbols.py reports it as "compat" and
 * fails if a compat method shadows one Darling implements on the same class). */
#import <Foundation/Foundation.h>

/* ---------------------------------------------------------------- NSString */
@implementation NSString (MacboxCompat)
- (BOOL)localizedCaseInsensitiveContainsString:(NSString *)str {
    return [self rangeOfString:str options:NSCaseInsensitiveSearch].location != NSNotFound;
}
- (NSString *)localizedUppercaseString { return [self uppercaseString]; }
- (NSString *)localizedLowercaseString { return [self lowercaseString]; }
- (NSString *)localizedCapitalizedString { return [self capitalizedString]; }

/* RFC 3986 percent-encoding: UTF-8 bytes whose character is not in the allowed
 * set are written as %XX (upper-case hex). */
- (NSString *)stringByAddingPercentEncodingWithAllowedCharacters:(NSCharacterSet *)allowed {
    const char *utf8 = [self UTF8String];
    if (!utf8) return nil;
    NSMutableString *out = [NSMutableString stringWithCapacity:strlen(utf8)];
    for (const unsigned char *p = (const unsigned char *)utf8; *p; p++) {
        if (*p < 0x80 && [allowed characterIsMember:(unichar)*p])
            [out appendFormat:@"%c", *p];
        else
            [out appendFormat:@"%%%02X", *p];
    }
    return out;
}
@end

/* ----------------------------------------------------------- NSCharacterSet */
static NSString *const kMBXUnreserved =
    @"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~";
static NSString *const kMBXSubDelims = @"!$&'()*+,;=";

static NSCharacterSet *mbx_set(NSString *extra) {
    return [NSCharacterSet characterSetWithCharactersInString:
               [NSString stringWithFormat:@"%@%@", kMBXUnreserved, extra]];
}

@implementation NSCharacterSet (MacboxCompat)
/* The sets follow RFC 3986: query/fragment = pchar / "/" / "?",
 * path = pchar / "/", host = unreserved / sub-delims / ":" / "[" / "]". */
+ (NSCharacterSet *)URLQueryAllowedCharacterSet {
    return mbx_set([NSString stringWithFormat:@"%@:@/?", kMBXSubDelims]);
}
+ (NSCharacterSet *)URLFragmentAllowedCharacterSet {
    return mbx_set([NSString stringWithFormat:@"%@:@/?", kMBXSubDelims]);
}
+ (NSCharacterSet *)URLPathAllowedCharacterSet {
    return mbx_set([NSString stringWithFormat:@"%@:@/", kMBXSubDelims]);
}
+ (NSCharacterSet *)URLHostAllowedCharacterSet {
    return mbx_set([NSString stringWithFormat:@"%@:[]", kMBXSubDelims]);
}
@end

/* --------------------------------------------------------------- NSCalendar */
@implementation NSCalendar (MacboxCompat)
- (NSInteger)component:(NSCalendarUnit)unit fromDate:(NSDate *)date {
    NSDateComponents *c = [self components:unit fromDate:date];
    switch (unit) {
    case NSCalendarUnitYear: return c.year;
    case NSCalendarUnitMonth: return c.month;
    case NSCalendarUnitDay: return c.day;
    case NSCalendarUnitHour: return c.hour;
    case NSCalendarUnitMinute: return c.minute;
    case NSCalendarUnitSecond: return c.second;
    case NSCalendarUnitWeekday: return c.weekday;
    default: return NSDateComponentUndefined;
    }
}
- (NSDate *)dateByAddingUnit:(NSCalendarUnit)unit value:(NSInteger)value toDate:(NSDate *)date options:(NSCalendarOptions)options {
    NSDateComponents *c = [NSDateComponents new];
    switch (unit) {
    case NSCalendarUnitYear: c.year = value; break;
    case NSCalendarUnitMonth: c.month = value; break;
    case NSCalendarUnitDay: c.day = value; break;
    case NSCalendarUnitHour: c.hour = value; break;
    case NSCalendarUnitMinute: c.minute = value; break;
    case NSCalendarUnitSecond: c.second = value; break;
    default: return nil;
    }
    return [self dateByAddingComponents:c toDate:date options:options];
}
- (NSDate *)startOfDayForDate:(NSDate *)date {
    NSDateComponents *c = [self components:NSCalendarUnitYear | NSCalendarUnitMonth | NSCalendarUnitDay fromDate:date];
    return [self dateFromComponents:c];
}
- (BOOL)isDateInToday:(NSDate *)date {
    return [[self startOfDayForDate:date] isEqualToDate:[self startOfDayForDate:[NSDate date]]];
}
@end

/* ------------------------------------------------------------ KVO default */
/* Darling's NSObject has no -observeValueForKeyPath:ofObject:change:context:, so
 * the common `[super observeValueForKeyPath:...]` fallback would be an unrecognized
 * selector. Like macOS, the base implementation raises. */
@implementation NSObject (MacboxCompatKVO)
- (void)observeValueForKeyPath:(NSString *)keyPath ofObject:(id)object change:(NSDictionary *)change context:(void *)context {
    [NSException raise:NSInternalInconsistencyException
                format:@"%@ was sent a KVO change for key path '%@' that it does not handle", self, keyPath];
}
@end
