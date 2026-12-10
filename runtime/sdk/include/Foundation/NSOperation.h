/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * Values cross-checked against the headers in darling-foundation include/Foundation. */
#ifndef _MACBOX_FOUNDATION_NSOPERATION_H
#define _MACBOX_FOUNDATION_NSOPERATION_H
#include <Foundation/NSObject.h>
@class NSString, NSArray<ObjectType>;
typedef NS_ENUM(NSInteger, NSOperationQueuePriority) {
    NSOperationQueuePriorityVeryLow = -8L, NSOperationQueuePriorityLow = -4L,
    NSOperationQueuePriorityNormal = 0, NSOperationQueuePriorityHigh = 4,
    NSOperationQueuePriorityVeryHigh = 8
};
typedef NS_ENUM(NSInteger, NSQualityOfService) {
    NSQualityOfServiceUserInteractive = 0x21, NSQualityOfServiceUserInitiated = 0x19,
    NSQualityOfServiceUtility = 0x11, NSQualityOfServiceBackground = 0x09,
    NSQualityOfServiceDefault = -1
};
static const NSInteger NSOperationQueueDefaultMaxConcurrentOperationCount = -1;

@interface NSOperation : NSObject
- (void)start;
- (void)main;
@property (readonly, getter=isCancelled) BOOL cancelled;
- (void)cancel;
@property (readonly, getter=isExecuting) BOOL executing;
@property (readonly, getter=isFinished) BOOL finished;
@property (readonly, getter=isReady) BOOL ready;
- (void)addDependency:(NSOperation *)op;
- (void)removeDependency:(NSOperation *)op;
@property (readonly, copy) NSArray<NSOperation *> *dependencies;
@property NSOperationQueuePriority queuePriority;
@property (copy) void (^completionBlock)(void);
- (void)waitUntilFinished;
@end

@interface NSBlockOperation : NSOperation
+ (instancetype)blockOperationWithBlock:(void (^)(void))block;
- (void)addExecutionBlock:(void (^)(void))block;
@property (readonly, copy) NSArray<void (^)(void)> *executionBlocks;
@end

@interface NSOperationQueue : NSObject
@property (class, readonly, strong) NSOperationQueue *currentQueue;
@property (class, readonly, strong) NSOperationQueue *mainQueue;
- (void)addOperation:(NSOperation *)op;
- (void)addOperations:(NSArray<NSOperation *> *)ops waitUntilFinished:(BOOL)wait;
- (void)addOperationWithBlock:(void (^)(void))block;
@property (readonly) NSUInteger operationCount;
@property NSInteger maxConcurrentOperationCount;
@property (getter=isSuspended) BOOL suspended;
@property (copy) NSString *name;
@property NSQualityOfService qualityOfService;
- (void)cancelAllOperations;
- (void)waitUntilAllOperationsAreFinished;
@end
#endif
