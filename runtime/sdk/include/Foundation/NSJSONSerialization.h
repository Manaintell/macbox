/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * Values cross-checked against darling-foundation include/Foundation/NSJSONSerialization.h. */
#ifndef _MACBOX_FOUNDATION_NSJSONSERIALIZATION_H
#define _MACBOX_FOUNDATION_NSJSONSERIALIZATION_H
#include <Foundation/NSObject.h>
@class NSData, NSError, NSInputStream, NSOutputStream;
typedef NS_OPTIONS(NSUInteger, NSJSONReadingOptions) {
    NSJSONReadingMutableContainers = (1UL << 0), NSJSONReadingMutableLeaves = (1UL << 1),
    NSJSONReadingFragmentsAllowed = (1UL << 2), NSJSONReadingAllowFragments = NSJSONReadingFragmentsAllowed
};
typedef NS_OPTIONS(NSUInteger, NSJSONWritingOptions) {
    NSJSONWritingPrettyPrinted = (1UL << 0), NSJSONWritingSortedKeys = (1UL << 1),
    NSJSONWritingFragmentsAllowed = (1UL << 2)
};
@interface NSJSONSerialization : NSObject
+ (BOOL)isValidJSONObject:(id)obj;
+ (NSData *)dataWithJSONObject:(id)obj options:(NSJSONWritingOptions)opt error:(NSError **)error;
+ (id)JSONObjectWithData:(NSData *)data options:(NSJSONReadingOptions)opt error:(NSError **)error;
@end
#endif
