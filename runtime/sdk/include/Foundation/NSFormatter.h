/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * NSFormatter, NSDateFormatter, NSNumberFormatter (ICU-backed in Darling).
 * Style values: darling-foundation include/Foundation/NSDateFormatter.h and
 * NSNumberFormatter.h define them as kCF*Style constants whose header is not in
 * the Darling sources; every value below is checked against Darling's output by
 * runtime/tests/darwin-bins/foundation_files.m (each style formats as expected). */
#ifndef _MACBOX_FOUNDATION_NSFORMATTER_H
#define _MACBOX_FOUNDATION_NSFORMATTER_H
#include <Foundation/NSObject.h>
@class NSString, NSDate, NSNumber, NSLocale, NSTimeZone, NSCalendar;
typedef NS_ENUM(NSUInteger, NSDateFormatterStyle) {
    NSDateFormatterNoStyle = 0, NSDateFormatterShortStyle = 1, NSDateFormatterMediumStyle = 2,
    NSDateFormatterLongStyle = 3, NSDateFormatterFullStyle = 4
};
typedef NS_ENUM(NSUInteger, NSNumberFormatterStyle) {
    NSNumberFormatterNoStyle = 0, NSNumberFormatterDecimalStyle = 1, NSNumberFormatterCurrencyStyle = 2,
    NSNumberFormatterPercentStyle = 3, NSNumberFormatterScientificStyle = 4, NSNumberFormatterSpellOutStyle = 5
};

@interface NSFormatter : NSObject <NSCopying, NSCoding>
- (NSString *)stringForObjectValue:(id)obj;
@end

@interface NSDateFormatter : NSFormatter
- (NSString *)stringFromDate:(NSDate *)date;
- (NSDate *)dateFromString:(NSString *)string;
+ (NSString *)localizedStringFromDate:(NSDate *)date dateStyle:(NSDateFormatterStyle)dstyle timeStyle:(NSDateFormatterStyle)tstyle;
@property (copy) NSString *dateFormat;
@property NSDateFormatterStyle dateStyle;
@property NSDateFormatterStyle timeStyle;
@property (copy) NSLocale *locale;
@property (copy) NSTimeZone *timeZone;
@property (copy) NSCalendar *calendar;
@end

@interface NSNumberFormatter : NSFormatter
- (NSString *)stringFromNumber:(NSNumber *)number;
- (NSNumber *)numberFromString:(NSString *)string;
+ (NSString *)localizedStringFromNumber:(NSNumber *)num numberStyle:(NSNumberFormatterStyle)nstyle;
@property NSNumberFormatterStyle numberStyle;
@property (copy) NSLocale *locale;
@property NSUInteger minimumFractionDigits;
@property NSUInteger maximumFractionDigits;
@property BOOL usesGroupingSeparator;
@property (copy) NSString *positiveFormat;
@property (copy) NSString *currencyCode;
@end
#endif
