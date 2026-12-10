/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * Prefer @autoreleasepool {} (emits objc_autoreleasePoolPush/Pop from libobjc). */
#ifndef _MACBOX_FOUNDATION_NSAUTORELEASEPOOL_H
#define _MACBOX_FOUNDATION_NSAUTORELEASEPOOL_H
#include <Foundation/NSObject.h>
__MACBOX_ARC_UNAVAILABLE
@interface NSAutoreleasePool : NSObject
+ (void)addObject:(id)anObject;
- (void)addObject:(id)anObject;
- (void)drain;
@end
#endif
