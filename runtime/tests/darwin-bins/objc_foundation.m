/* macbox darwin-bins test: Objective-C + ARC + Foundation on Darling.
 * Build: mac-cc -fobjc-arc -framework Foundation -o objc_foundation objc_foundation.m
 * SPDX-License-Identifier: MIT OR Apache-2.0 */
#import <Foundation/Foundation.h>
#import <objc/runtime.h>

static int deallocs = 0;

@interface Person : NSObject
@property (nonatomic, copy) NSString *name;
@property (nonatomic) NSInteger age;
- (instancetype)initWithName:(NSString *)name age:(NSInteger)age;
- (NSString *)greeting;
@end

@implementation Person
- (instancetype)initWithName:(NSString *)name age:(NSInteger)age {
    if ((self = [super init])) { _name = [name copy]; _age = age; }
    return self;
}
- (NSString *)greeting { return [NSString stringWithFormat:@"%@ is %ld", self.name, (long)self.age]; }
- (void)dealloc { deallocs++; }
@end

@interface Ticker : NSObject
@property (nonatomic) int ticks;
- (void)tick:(NSTimer *)t;
- (void)gotNote:(NSNotification *)n;
@end
@implementation Ticker
- (void)tick:(NSTimer *)t {
    self.ticks++;
    printf("timer tick %d\n", self.ticks);
    if (self.ticks == 3) [t invalidate];
}
- (void)gotNote:(NSNotification *)n {
    printf("notification: %s value=%d\n", [n.name UTF8String], [n.userInfo[@"v"] intValue]);
}
@end

int main(int argc, const char **argv) {
    @autoreleasepool {
        /* NSString */
        NSString *s = @"Hello";
        NSString *t = [s stringByAppendingString:@", Darling"];
        printf("string: %s len=%lu upper=%s\n", [t UTF8String], (unsigned long)t.length, [t.uppercaseString UTF8String]);
        printf("hasPrefix=%d hasSuffix=%d range.loc=%lu\n", [t hasPrefix:@"Hell"], [t hasSuffix:@"ing"],
               (unsigned long)[t rangeOfString:@"Darling"].location);
        NSArray<NSString *> *parts = [@"a,b,c" componentsSeparatedByString:@","];
        printf("split count=%lu joined=%s\n", (unsigned long)parts.count, [[parts componentsJoinedByString:@"+"] UTF8String]);
        NSMutableString *ms = [NSMutableString stringWithString:@"mut"];
        [ms appendFormat:@"-%d-%@", 7, @"x"];
        printf("mutable: %s int=%d\n", [ms UTF8String], [@"123" intValue]);

        /* NSArray / NSNumber */
        NSArray *nums = @[@3, @1, @2];
        NSArray *sorted = [nums sortedArrayUsingSelector:@selector(compare:)];
        int sum = 0;
        for (NSNumber *n in sorted) sum += n.intValue;
        printf("array: count=%lu first=%d last=%d sum=%d\n", (unsigned long)sorted.count,
               [sorted.firstObject intValue], [sorted.lastObject intValue], sum);
        NSMutableArray *ma = [NSMutableArray array];
        for (int i = 0; i < 5; i++) [ma addObject:@(i * i)];
        [ma removeObjectAtIndex:0];
        printf("mutable array: %s\n", [[ma componentsJoinedByString:@","] UTF8String]);
        __block int blockSum = 0;
        [ma enumerateObjectsUsingBlock:^(id obj, NSUInteger idx, BOOL *stop) { blockSum += [obj intValue]; }];
        printf("block enumerate sum=%d double=%.2f bool=%d\n", blockSum, [@2.5 doubleValue], [@YES boolValue]);

        /* NSDictionary */
        NSDictionary<NSString *, NSNumber *> *d = @{ @"one": @1, @"two": @2, @"three": @3 };
        NSArray *keys = [d.allKeys sortedArrayUsingSelector:@selector(compare:)];
        printf("dict: count=%lu two=%d keys=%s\n", (unsigned long)d.count, d[@"two"].intValue,
               [[keys componentsJoinedByString:@","] UTF8String]);
        NSMutableDictionary *md = [NSMutableDictionary dictionary];
        md[@"k"] = @"v";
        [md setObject:@"w" forKey:@"k2"];
        [md removeObjectForKey:@"k"];
        printf("mutable dict: count=%lu k2=%s missing=%s\n", (unsigned long)md.count, [md[@"k2"] UTF8String],
               md[@"k"] == nil ? "nil" : "present");

        /* custom class + ARC */
        __weak Person *weakP = nil;
        @autoreleasepool {
            Person *p = [[Person alloc] initWithName:@"Ada" age:36];
            weakP = p;
            printf("person: %s class=%s\n", [[p greeting] UTF8String], class_getName([p class]));
        }
        printf("arc: deallocs=%d weak=%s\n", deallocs, weakP == nil ? "nil" : "alive");

        /* NSNotificationCenter */
        Ticker *ticker = [Ticker new];
        [[NSNotificationCenter defaultCenter] addObserver:ticker selector:@selector(gotNote:) name:@"MacboxNote" object:nil];
        [[NSNotificationCenter defaultCenter] postNotificationName:@"MacboxNote" object:nil userInfo:@{ @"v": @99 }];
        [[NSNotificationCenter defaultCenter] removeObserver:ticker];
        [[NSNotificationCenter defaultCenter] postNotificationName:@"MacboxNote" object:nil userInfo:@{ @"v": @100 }];

        /* NSRunLoop + NSTimer */
        [NSTimer scheduledTimerWithTimeInterval:0.05 target:ticker selector:@selector(tick:) userInfo:nil repeats:YES];
        NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:5.0];
        while (ticker.ticks < 3 && [deadline timeIntervalSinceNow] > 0)
            [[NSRunLoop currentRunLoop] runMode:NSDefaultRunLoopMode beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.1]];
        printf("runloop: ticks=%d\n", ticker.ticks);

        /* NSProcessInfo + NSLog (NSLog goes to stderr with a timestamp prefix) */
        printf("processInfo: args=%lu pid_ok=%d\n", (unsigned long)[NSProcessInfo processInfo].arguments.count,
               [NSProcessInfo processInfo].processIdentifier > 0);
        NSLog(@"NSLog works: %d %@", 42, @"ok");
        printf("done\n");
    }
    return 0;
}
