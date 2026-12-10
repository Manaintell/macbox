// 03-objc-foundation-cli: everyday Foundation in Objective-C with ARC: collections, KVC,
// NSJSONSerialization, NSFileManager, blocks, GCD (queues, groups, semaphores), NSDate
// formatting, NSRegularExpression, NSNotificationCenter. Ends with "RESULT PASS"/"RESULT FAIL n".
#import <Foundation/Foundation.h>

static int failures = 0;
static void check(NSString *name, BOOL ok) {
    printf("CHECK %-26s %s\n", name.UTF8String, ok ? "ok" : "FAIL");
    if (!ok) failures++;
}

@interface Person : NSObject
@property (nonatomic, copy) NSString *name;
@property (nonatomic) NSInteger age;
@end
@implementation Person
@end

int main(int argc, const char *argv[]) {
    @autoreleasepool {
        printf("03-objc-foundation-cli %s\n", [[NSProcessInfo processInfo] operatingSystemVersionString].UTF8String);

        // collections + KVC + sorting + predicates
        NSMutableArray<Person *> *people = [NSMutableArray array];
        NSArray *names = @[ @"Ada", @"Grace", @"Linus", @"Margaret", @"Ken" ];
        for (NSUInteger i = 0; i < names.count; i++) {
            Person *p = [Person new];
            p.name = names[i];
            p.age = 30 + (NSInteger)i * 7;
            [people addObject:p];
        }
        NSArray *sorted = [people sortedArrayUsingDescriptors:@[ [NSSortDescriptor sortDescriptorWithKey:@"age" ascending:NO] ]];
        check(@"sort-descriptor", [[sorted.firstObject name] isEqualToString:@"Ken"]);
        NSArray *older = [people filteredArrayUsingPredicate:[NSPredicate predicateWithFormat:@"age > 40"]];
        check(@"predicate", older.count == 3);
        NSNumber *avg = [people valueForKeyPath:@"@avg.age"];
        check(@"kvc-collection-op", avg.integerValue == 44);
        NSMutableDictionary *dict = [NSMutableDictionary dictionary];
        for (Person *p in people) dict[p.name] = @(p.age);
        NSSet *set = [NSSet setWithArray:@[ @1, @2, @2, @3 ]];
        check(@"dictionary+set", [dict[@"Grace"] integerValue] == 37 && set.count == 3);

        // JSON round trip
        NSDictionary *doc = @{ @"app" : @"realapps", @"people" : [people valueForKey:@"name"], @"version" : @2 };
        NSError *err = nil;
        NSData *json = [NSJSONSerialization dataWithJSONObject:doc options:NSJSONWritingSortedKeys error:&err];
        check(@"json-encode", json != nil && err == nil);
        NSDictionary *back = [NSJSONSerialization JSONObjectWithData:json options:0 error:&err];
        check(@"json-decode", [back[@"people"] count] == 5 && [back[@"version"] isEqual:@2]);

        // NSFileManager
        NSFileManager *fm = [NSFileManager defaultManager];
        NSString *dir = [NSTemporaryDirectory() stringByAppendingPathComponent:@"realapps-objc"];
        [fm removeItemAtPath:dir error:nil];
        check(@"fm-createDirectory", [fm createDirectoryAtPath:dir withIntermediateDirectories:YES attributes:nil error:&err]);
        NSString *file = [dir stringByAppendingPathComponent:@"doc.json"];
        check(@"nsdata-writeToFile", [json writeToFile:file options:NSDataWritingAtomic error:&err]);
        NSDictionary *attrs = [fm attributesOfItemAtPath:file error:&err];
        check(@"fm-attributes", [attrs fileSize] == json.length);
        NSArray *listing = [fm contentsOfDirectoryAtPath:dir error:&err];
        check(@"fm-contentsOfDirectory", [listing containsObject:@"doc.json"]);
        NSString *text = [NSString stringWithContentsOfFile:file encoding:NSUTF8StringEncoding error:&err];
        check(@"string-contentsOfFile", [text containsString:@"Margaret"]);
        check(@"fm-remove", [fm removeItemAtPath:dir error:&err]);

        // blocks + GCD
        __block NSInteger sum = 0;
        dispatch_queue_t serial = dispatch_queue_create("realapps.serial", DISPATCH_QUEUE_SERIAL);
        dispatch_group_t group = dispatch_group_create();
        for (int i = 1; i <= 100; i++) {
            dispatch_group_async(group, dispatch_get_global_queue(QOS_CLASS_DEFAULT, 0), ^{
                dispatch_sync(serial, ^{ sum += i; });
            });
        }
        long waited = dispatch_group_wait(group, dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC));
        check(@"gcd-group", waited == 0 && sum == 5050);
        dispatch_semaphore_t sem = dispatch_semaphore_create(0);
        __block BOOL ranAfter = NO;
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 50 * NSEC_PER_MSEC), dispatch_get_global_queue(0, 0), ^{
            ranAfter = YES;
            dispatch_semaphore_signal(sem);
        });
        dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC));
        check(@"gcd-after+semaphore", ranAfter);
        __block NSInteger applied = 0;
        dispatch_apply(16, dispatch_get_global_queue(0, 0), ^(size_t i) { __atomic_add_fetch(&applied, 1, __ATOMIC_SEQ_CST); });
        check(@"gcd-apply", applied == 16);
        NSArray *mapped = ^NSArray *(NSArray *in, NSString * (^f)(NSString *)) {
            NSMutableArray *o = [NSMutableArray array];
            for (NSString *s in in) [o addObject:f(s)];
            return o;
        }(names, ^NSString *(NSString *s) { return s.uppercaseString; });
        check(@"blocks-map", [mapped[1] isEqualToString:@"GRACE"]);

        // main run loop + timer
        __block int ticks = 0;
        NSTimer *timer = [NSTimer scheduledTimerWithTimeInterval:0.02 repeats:YES block:^(NSTimer *t) { if (++ticks == 3) [t invalidate]; }];
        [[NSRunLoop currentRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.5]];
        check(@"nstimer-runloop", ticks == 3 && !timer.valid);

        // formatting, regex, notifications
        NSDateFormatter *df = [NSDateFormatter new];
        df.locale = [NSLocale localeWithLocaleIdentifier:@"en_US_POSIX"];
        df.timeZone = [NSTimeZone timeZoneForSecondsFromGMT:0];
        df.dateFormat = @"yyyy-MM-dd'T'HH:mm:ss";
        check(@"dateformatter", [[df stringFromDate:[NSDate dateWithTimeIntervalSince1970:0]] isEqualToString:@"1970-01-01T00:00:00"]);
        NSNumberFormatter *nf = [NSNumberFormatter new];
        nf.locale = [NSLocale localeWithLocaleIdentifier:@"en_US"];
        nf.numberStyle = NSNumberFormatterDecimalStyle;
        check(@"numberformatter", [[nf stringFromNumber:@1234567] isEqualToString:@"1,234,567"]);
        NSRegularExpression *re = [NSRegularExpression regularExpressionWithPattern:@"[A-Z][a-z]+" options:0 error:&err];
        check(@"regex", [re numberOfMatchesInString:@"Ada and Grace met Ken" options:0 range:NSMakeRange(0, 21)] == 3);
        __block BOOL notified = NO;
        id obs = [[NSNotificationCenter defaultCenter] addObserverForName:@"RealAppsPing" object:nil queue:nil usingBlock:^(NSNotification *n) { notified = [n.userInfo[@"k"] isEqual:@1]; }];
        [[NSNotificationCenter defaultCenter] postNotificationName:@"RealAppsPing" object:nil userInfo:@{ @"k" : @1 }];
        [[NSNotificationCenter defaultCenter] removeObserver:obs];
        check(@"notificationcenter", notified);
        NSString *uuid = [NSUUID UUID].UUIDString;
        check(@"nsuuid", uuid.length == 36);

        if (failures) printf("RESULT FAIL %d\n", failures); else printf("RESULT PASS\n");
    }
    return failures ? 1 : 0;
}
