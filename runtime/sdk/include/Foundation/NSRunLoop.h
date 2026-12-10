/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0 */
#ifndef _MACBOX_FOUNDATION_NSRUNLOOP_H
#define _MACBOX_FOUNDATION_NSRUNLOOP_H
#include <Foundation/NSObject.h>
#include <Foundation/NSDate.h>
@class NSTimer, NSString, NSArray<ObjectType>;
typedef NSString *NSRunLoopMode;
__BEGIN_DECLS
FOUNDATION_EXPORT NSRunLoopMode const NSDefaultRunLoopMode;
FOUNDATION_EXPORT NSRunLoopMode const NSRunLoopCommonModes;
__END_DECLS

@interface NSRunLoop : NSObject
@property (class, readonly, strong) NSRunLoop *currentRunLoop;
@property (class, readonly, strong) NSRunLoop *mainRunLoop;
@property (readonly, copy) NSRunLoopMode currentMode;
- (void)addTimer:(NSTimer *)timer forMode:(NSRunLoopMode)mode;
- (NSDate *)limitDateForMode:(NSRunLoopMode)mode;
- (void)run;
- (void)runUntilDate:(NSDate *)limitDate;
- (BOOL)runMode:(NSRunLoopMode)mode beforeDate:(NSDate *)limitDate;
- (void)performSelector:(SEL)aSelector target:(id)target argument:(id)arg order:(NSUInteger)order modes:(NSArray<NSRunLoopMode> *)modes;
@end

@interface NSObject (NSDelayedPerforming)
- (void)performSelector:(SEL)aSelector withObject:(id)anArgument afterDelay:(NSTimeInterval)delay;
+ (void)cancelPreviousPerformRequestsWithTarget:(id)aTarget;
@end
#endif
