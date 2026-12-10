/* macbox darwin-bins sample app: concurrency code a typical small macOS app
 * contains -- blocks, GCD (global/serial/concurrent queues, groups,
 * semaphores, once, after, apply, barriers, timers), NSOperationQueue,
 * NSTimer, NSNotificationCenter, KVO, main-thread hops, background loading of
 * a URL. Ends with dispatch_main() draining main-queue work.
 * Build: mac-cc -fobjc-arc -framework Foundation -o foundation_async foundation_async.m
 * SPDX-License-Identifier: MIT OR Apache-2.0 */
#import <Foundation/Foundation.h>
#import <dispatch/dispatch.h>

typedef int (^IntOp)(int);

@interface Counter : NSObject
@property (nonatomic) NSInteger value;
@property (strong) dispatch_queue_t queue;   /* dispatch objects are ObjC objects under ARC */
@end
@implementation Counter
@end

@interface Observer : NSObject
@property (nonatomic) NSMutableArray<NSString *> *seen;
@end
@implementation Observer
- (instancetype)init { if ((self = [super init])) _seen = [NSMutableArray array]; return self; }
- (void)observeValueForKeyPath:(NSString *)keyPath ofObject:(id)object change:(NSDictionary *)change context:(void *)context {
    [self.seen addObject:[NSString stringWithFormat:@"%@:%@->%@", keyPath, change[NSKeyValueChangeOldKey], change[NSKeyValueChangeNewKey]]];
}
- (void)gotNote:(NSNotification *)n {
    [self.seen addObject:[NSString stringWithFormat:@"note:%@", n.userInfo[@"k"]]];
}
@end

static void finish(void) {
    printf("main queue drained, exiting\n");
    fflush(stdout);
    exit(0);
}

int main(int argc, const char **argv) {
    @autoreleasepool {
        /* --- blocks */
        __block int captured = 5;
        IntOp add = ^int(int x) { return x + captured; };
        captured = 10;
        IntOp heapCopy = [add copy];   /* ARC code copies blocks with -copy (Block_copy is for MRC) */
        NSArray *ops = @[[^int(int x) { return x * 2; } copy], [add copy]];
        int r = 1;
        for (IntOp op in ops) r = op(r);
        printf("blocks: add(1)=%d copied(2)=%d chain=%d\n", add(1), heapCopy(2), r);

        /* --- global queue + group + semaphore */
        dispatch_queue_t global = dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0);
        dispatch_group_t group = dispatch_group_create();
        NSMutableArray *results = [NSMutableArray array];
        dispatch_queue_t lock = dispatch_queue_create("org.macbox.lock", DISPATCH_QUEUE_SERIAL);
        for (int i = 1; i <= 8; i++) {
            dispatch_group_async(group, global, ^{
                int sq = i * i;
                dispatch_sync(lock, ^{ [results addObject:@(sq)]; });
            });
        }
        long waited = dispatch_group_wait(group, dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC));
        NSNumber *sum = [results valueForKeyPath:@"@sum.self"];
        printf("group: waited=%ld count=%lu sum=%d\n", waited, (unsigned long)results.count, sum.intValue);

        dispatch_semaphore_t sem = dispatch_semaphore_create(0);
        __block BOOL ranOnBackground = NO;
        dispatch_async(global, ^{
            ranOnBackground = ![NSThread isMainThread];
            dispatch_semaphore_signal(sem);
        });
        long sw = dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC));
        printf("semaphore: wait=%ld background=%d\n", sw, ranOnBackground);

        /* --- serial queue ordering, concurrent queue + barrier, apply, once */
        dispatch_queue_t serial = dispatch_queue_create("org.macbox.serial", DISPATCH_QUEUE_SERIAL);
        NSMutableString *order = [NSMutableString string];
        for (int i = 0; i < 5; i++) dispatch_async(serial, ^{ [order appendFormat:@"%d", i]; });
        dispatch_sync(serial, ^{});
        printf("serial: order=%s label=%s\n", order.UTF8String, dispatch_queue_get_label(serial));

        dispatch_queue_t conc = dispatch_queue_create("org.macbox.concurrent", DISPATCH_QUEUE_CONCURRENT);
        NSMutableArray *shared = [NSMutableArray array];
        for (int i = 0; i < 4; i++) dispatch_async(conc, ^{ dispatch_sync(lock, ^{ [shared addObject:@(i)]; }); });
        __block NSUInteger atBarrier = 0;
        dispatch_barrier_sync(conc, ^{ atBarrier = shared.count; });
        printf("barrier: saw=%lu\n", (unsigned long)atBarrier);

        __block long applied = 0;
        dispatch_apply(10, global, ^(size_t i) { __sync_fetch_and_add(&applied, (long)i); });
        static dispatch_once_t once;
        __block int onceCount = 0;
        for (int i = 0; i < 3; i++) dispatch_once(&once, ^{ onceCount++; });
        printf("apply: sum=%ld once=%d\n", applied, onceCount);

        Counter *counter = [Counter new];
        counter.queue = dispatch_queue_create("org.macbox.counter", DISPATCH_QUEUE_SERIAL);
        dispatch_apply(100, global, ^(size_t i) { dispatch_sync(counter.queue, ^{ counter.value++; }); });
        printf("counter: %ld\n", (long)counter.value);

        /* --- NSOperationQueue */
        NSOperationQueue *oq = [NSOperationQueue new];
        oq.maxConcurrentOperationCount = 2;
        NSMutableArray *opLog = [NSMutableArray array];
        NSBlockOperation *first = [NSBlockOperation blockOperationWithBlock:^{ dispatch_sync(lock, ^{ [opLog addObject:@"first"]; }); }];
        NSBlockOperation *second = [NSBlockOperation blockOperationWithBlock:^{ dispatch_sync(lock, ^{ [opLog addObject:@"second"]; }); }];
        [second addDependency:first];
        [oq addOperations:@[second, first] waitUntilFinished:YES];
        [oq addOperationWithBlock:^{ dispatch_sync(lock, ^{ [opLog addObject:@"third"]; }); }];
        [oq waitUntilAllOperationsAreFinished];
        printf("operations: %s finished=%d\n", [[opLog componentsJoinedByString:@","] UTF8String], second.isFinished);

        /* --- notifications and KVO */
        Observer *obs = [Observer new];
        NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
        [nc addObserver:obs selector:@selector(gotNote:) name:@"MBXNote" object:nil];
        __block int blockNotes = 0;
        id token = [nc addObserverForName:@"MBXNote" object:nil queue:nil usingBlock:^(NSNotification *n) { blockNotes++; }];
        [nc postNotificationName:@"MBXNote" object:nil userInfo:@{@"k": @"v1"}];
        [nc removeObserver:token];
        [nc postNotificationName:@"MBXNote" object:nil userInfo:@{@"k": @"v2"}];
        [nc removeObserver:obs];
        [nc postNotificationName:@"MBXNote" object:nil userInfo:@{@"k": @"v3"}];
        Counter *kvo = [Counter new];
        [kvo addObserver:obs forKeyPath:@"value" options:NSKeyValueObservingOptionOld | NSKeyValueObservingOptionNew context:NULL];
        kvo.value = 3;
        kvo.value = 4;
        [kvo removeObserver:obs forKeyPath:@"value"];
        kvo.value = 5;
        printf("observed: %s blockNotes=%d\n", [[obs.seen componentsJoinedByString:@" "] UTF8String], blockNotes);

        /* --- load a URL on a background queue, deliver on a semaphore.
         * (NSURLSession is not usable on Darling: +sharedSession throws.) */
        NSString *tmp = [NSTemporaryDirectory() stringByAppendingPathComponent:@"macbox-async.txt"];
        [@"payload loaded in the background" writeToFile:tmp atomically:YES encoding:NSUTF8StringEncoding error:nil];
        dispatch_semaphore_t done = dispatch_semaphore_create(0);
        __block NSString *got = nil;
        NSURL *url = [NSURL fileURLWithPath:tmp];
        dispatch_async(global, ^{
            NSError *error = nil;
            NSData *data = [NSData dataWithContentsOfURL:url options:0 error:&error];
            got = data ? [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding] : error.localizedDescription;
            dispatch_semaphore_signal(done);
        });
        long uw = dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 10 * NSEC_PER_SEC));
        printf("url load: wait=%ld body=%s\n", uw, got.UTF8String);
        [[NSFileManager defaultManager] removeItemAtPath:tmp error:nil];

        /* --- main queue + run loop: dispatch_after, timers, performSelector */
        NSMutableArray *mainLog = [NSMutableArray array];
        dispatch_async(global, ^{
            dispatch_async(dispatch_get_main_queue(), ^{ [mainLog addObject:[NSString stringWithFormat:@"hop-main=%d", [NSThread isMainThread]]]; });
        });
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(0.2 * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{
            [mainLog addObject:@"after"];
        });
        __block int ticks = 0;
        [NSTimer scheduledTimerWithTimeInterval:0.05 repeats:YES block:^(NSTimer *t) {
            if (++ticks == 3) { [t invalidate]; [mainLog addObject:@"timer3"]; }
        }];
        dispatch_source_t src = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, 0, global);
        __block int fires = 0;
        dispatch_source_set_timer(src, dispatch_time(DISPATCH_TIME_NOW, 10 * NSEC_PER_MSEC), 10 * NSEC_PER_MSEC, 0);
        dispatch_source_set_event_handler(src, ^{ if (++fires == 3) dispatch_source_cancel(src); });
        dispatch_resume(src);
        [[NSRunLoop currentRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.6]];
        [mainLog sortUsingSelector:@selector(compare:)];
        printf("main: %s sourceFires=%d\n", [[mainLog componentsJoinedByString:@","] UTF8String], fires);

        /* dispatch_main() never returns: the last main-queue block exits. */
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(0.1 * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{ finish(); });
        fflush(stdout);
    }
    dispatch_main();
}
