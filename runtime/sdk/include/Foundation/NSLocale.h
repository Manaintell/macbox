/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * NSLocale, NSTimeZone, NSCalendar, NSDateComponents.
 * NSCalendarUnit: darling-foundation include/Foundation/NSCalendar.h defines these
 * as kCFCalendarUnit* values, whose header is not in the Darling sources; the
 * values below are the ones runtime/tests/darwin-bins/foundation_files.m checks
 * against Darling's results (each unit returns the expected field). */
#ifndef _MACBOX_FOUNDATION_NSLOCALE_H
#define _MACBOX_FOUNDATION_NSLOCALE_H
#include <Foundation/NSObject.h>
#include <Foundation/NSDate.h>
@class NSString, NSArray<ObjectType>;
typedef NSString *NSLocaleKey;
typedef NSString *NSCalendarIdentifier;
__BEGIN_DECLS
FOUNDATION_EXPORT NSLocaleKey const NSLocaleIdentifier;
/* Darling bug (v0.1.20260608): this constant's value is the string
 * "NSCalendarIdentifierGregorian", not "gregorian", so
 * -[NSCalendar initWithCalendarIdentifier:] returns nil for it. */
FOUNDATION_EXPORT NSCalendarIdentifier const NSCalendarIdentifierGregorian;
__END_DECLS

@interface NSLocale : NSObject <NSCopying, NSSecureCoding>
+ (instancetype)localeWithLocaleIdentifier:(NSString *)ident;
- (instancetype)initWithLocaleIdentifier:(NSString *)string;
@property (class, readonly, copy) NSLocale *currentLocale;
@property (class, readonly, copy) NSLocale *systemLocale;
@property (class, readonly, copy) NSArray<NSString *> *preferredLanguages;
@property (readonly, copy) NSString *localeIdentifier;
- (id)objectForKey:(NSLocaleKey)key;
@end

@interface NSTimeZone : NSObject <NSCopying, NSSecureCoding>
+ (instancetype)timeZoneWithName:(NSString *)tzName;
+ (instancetype)timeZoneForSecondsFromGMT:(NSInteger)seconds;
+ (instancetype)timeZoneWithAbbreviation:(NSString *)abbreviation;
@property (class, readonly, copy) NSTimeZone *localTimeZone;
@property (class, readonly, copy) NSTimeZone *systemTimeZone;
@property (class, copy) NSTimeZone *defaultTimeZone;
@property (readonly, copy) NSString *name;
@property (readonly) NSInteger secondsFromGMT;
@property (readonly, copy) NSString *abbreviation;
@end

typedef NS_OPTIONS(NSUInteger, NSCalendarUnit) {
    NSCalendarUnitYear = 1UL << 2, NSCalendarUnitMonth = 1UL << 3, NSCalendarUnitDay = 1UL << 4,
    NSCalendarUnitHour = 1UL << 5, NSCalendarUnitMinute = 1UL << 6, NSCalendarUnitSecond = 1UL << 7,
    NSCalendarUnitWeekday = 1UL << 9
};
typedef NSUInteger NSCalendarOptions; /* pass 0; the option constants are not declared */
enum { NSDateComponentUndefined = NSIntegerMax };

@interface NSDateComponents : NSObject <NSCopying, NSSecureCoding>
@property NSInteger era;
@property NSInteger year;
@property NSInteger month;
@property NSInteger day;
@property NSInteger hour;
@property NSInteger minute;
@property NSInteger second;
@property NSInteger nanosecond;
@property NSInteger weekday;
@property (copy) NSTimeZone *timeZone;
@property (copy) NSCalendar *calendar;
@property (readonly, copy) NSDate *date;
@end

@interface NSCalendar : NSObject <NSCopying, NSSecureCoding>
@property (class, readonly, copy) NSCalendar *currentCalendar;
- (instancetype)initWithCalendarIdentifier:(NSCalendarIdentifier)ident;
@property (readonly, copy) NSCalendarIdentifier calendarIdentifier;
@property (copy) NSTimeZone *timeZone;
@property (copy) NSLocale *locale;
@property NSUInteger firstWeekday;
- (NSDateComponents *)components:(NSCalendarUnit)unitFlags fromDate:(NSDate *)date;
- (NSDateComponents *)components:(NSCalendarUnit)unitFlags fromDate:(NSDate *)startingDate toDate:(NSDate *)resultDate options:(NSCalendarOptions)opts;
- (NSDate *)dateFromComponents:(NSDateComponents *)comps;
- (NSDate *)dateByAddingComponents:(NSDateComponents *)comps toDate:(NSDate *)date options:(NSCalendarOptions)opts;
/* Darling lacks these four; macbox compat implements them on top of the above. */
- (NSInteger)component:(NSCalendarUnit)unit fromDate:(NSDate *)date;
- (NSDate *)dateByAddingUnit:(NSCalendarUnit)unit value:(NSInteger)value toDate:(NSDate *)date options:(NSCalendarOptions)options;
- (NSDate *)startOfDayForDate:(NSDate *)date;
- (BOOL)isDateInToday:(NSDate *)date;
@end
#endif
