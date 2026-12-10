/* macbox darwin-bins sample app: the collection/string code a typical small
 * macOS app contains -- Objective-C literals and subscripting, NSString,
 * NSArray/NSDictionary/NSSet/NSIndexSet, predicates, sort descriptors, KVC,
 * regular expressions, attributed strings, exceptions.
 * Build: mac-cc -fobjc-arc -framework Foundation -o foundation_collections foundation_collections.m
 * SPDX-License-Identifier: MIT OR Apache-2.0 */
#import <Foundation/Foundation.h>

@interface Item : NSObject
@property (nonatomic, copy) NSString *name;
@property (nonatomic) NSInteger price;
@property (nonatomic, copy) NSArray<NSString *> *tags;
+ (instancetype)itemWithName:(NSString *)name price:(NSInteger)price tags:(NSArray<NSString *> *)tags;
@end
@implementation Item
+ (instancetype)itemWithName:(NSString *)name price:(NSInteger)price tags:(NSArray<NSString *> *)tags {
    Item *i = [Item new];
    i.name = name; i.price = price; i.tags = tags;
    return i;
}
- (NSString *)description { return [NSString stringWithFormat:@"%@($%ld)", self.name, (long)self.price]; }
@end

static NSString *joined(id<NSFastEnumeration> c) {
    NSMutableArray *a = [NSMutableArray array];
    for (id o in c) [a addObject:[o description]];
    return [a componentsJoinedByString:@","];
}

int main(int argc, const char **argv) {
    @autoreleasepool {
        /* --- literals, boxing, subscripting */
        NSArray *nums = @[@1, @2.5, @YES, @'c', @(3 + 4)];
        NSInteger answer = 42;
        CGFloat ratio = 0.75;
        NSDictionary *d = @{@"answer": @(answer), @"ratio": @(ratio), @"name": @"macbox", @"list": @[@"a", @"b"]};
        NSMutableArray *ma = [nums mutableCopy];
        ma[0] = @10;
        ma[ma.count] = @"appended";
        NSMutableDictionary *md = [d mutableCopy];
        md[@"extra"] = @[@1, @{@"nested": @"yes"}];
        printf("literals: count=%lu second=%.1f bool=%d char=%c sum=%d\n", (unsigned long)nums.count,
               [nums[1] doubleValue], [nums[2] boolValue], [nums[3] charValue], [nums[4] intValue]);
        printf("subscript: first=%d last=%s answer=%ld ratio=%.2f list1=%s nested=%s\n", [ma[0] intValue],
               [ma.lastObject UTF8String], (long)[d[@"answer"] integerValue], [d[@"ratio"] doubleValue],
               [d[@"list"][1] UTF8String], [md[@"extra"][1][@"nested"] UTF8String]);
        const char *cstr = "boxed C string";
        NSString *boxed = @(cstr);
        printf("boxed: %s len=%lu\n", boxed.UTF8String, (unsigned long)boxed.length);

        /* --- NSString */
        NSString *s = @"  The quick brown fox jumps over the lazy dog  ";
        NSString *t = [s stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceCharacterSet]];
        NSArray *words = [t componentsSeparatedByCharactersInSet:[NSCharacterSet whitespaceCharacterSet]];
        printf("string: trimmed=[%s] words=%lu contains=%d ci=%d\n", t.UTF8String, (unsigned long)words.count,
               [t containsString:@"fox"], [t localizedCaseInsensitiveContainsString:@"LAZY"]);
        printf("string: upper=%s cap=%s\n", [[t substringToIndex:9] uppercaseString].UTF8String,
               [@"hello world" capitalizedString].UTF8String);
        NSString *repl = [t stringByReplacingOccurrencesOfString:@"o" withString:@"0" options:0 range:NSMakeRange(0, 20)];
        printf("string: replaced=%s\n", repl.UTF8String);
        NSMutableString *ms = [NSMutableString stringWithString:@"a-b-c"];
        NSUInteger n = [ms replaceOccurrencesOfString:@"-" withString:@"+" options:0 range:NSMakeRange(0, ms.length)];
        [ms insertString:@"[" atIndex:0];
        [ms appendString:@"]"];
        printf("mutable: %s replaced=%lu\n", ms.UTF8String, (unsigned long)n);
        NSArray *lines = [@"one\ntwo\nthree" componentsSeparatedByCharactersInSet:[NSCharacterSet newlineCharacterSet]];
        printf("lines=%lu numeric-compare=%ld\n", (unsigned long)lines.count,
               (long)[@"file10" compare:@"file9" options:NSNumericSearch]);
        NSString *path = [@"/tmp/macbox" stringByAppendingPathComponent:@"report.final.json"];
        printf("path: last=%s ext=%s base=%s dir=%s comps=%lu\n", path.lastPathComponent.UTF8String,
               path.pathExtension.UTF8String, path.lastPathComponent.stringByDeletingPathExtension.UTF8String,
               path.stringByDeletingLastPathComponent.UTF8String, (unsigned long)path.pathComponents.count);
        NSString *q = [@"a b&c=d/é" stringByAddingPercentEncodingWithAllowedCharacters:[NSCharacterSet URLQueryAllowedCharacterSet]];
        printf("percent: %s back=%s\n", q.UTF8String, q.stringByRemovingPercentEncoding.UTF8String);
        NSString *fmt = [NSString stringWithFormat:@"%@|%5.2f|%03d|%-4s|%lu|%@", @"obj", 3.14159, 7, "ab", 99UL, @[@1, @2].firstObject];
        printf("format: %s\n", fmt.UTF8String);
        NSData *utf8 = [@"héllo" dataUsingEncoding:NSUTF8StringEncoding];
        printf("encoding: bytes=%lu roundtrip=%s\n", (unsigned long)utf8.length,
               [[NSString alloc] initWithData:utf8 encoding:NSUTF8StringEncoding].UTF8String);

        /* --- NSArray */
        NSArray<Item *> *items = @[[Item itemWithName:@"pear" price:3 tags:@[@"fruit"]],
                                   [Item itemWithName:@"apple" price:2 tags:@[@"fruit", @"red"]],
                                   [Item itemWithName:@"bread" price:4 tags:@[@"bakery"]],
                                   [Item itemWithName:@"cherry" price:9 tags:@[@"fruit", @"red"]]];
        NSArray *byName = [items sortedArrayUsingDescriptors:@[[NSSortDescriptor sortDescriptorWithKey:@"name" ascending:YES]]];
        NSArray *byPrice = [items sortedArrayUsingComparator:^NSComparisonResult(Item *a, Item *b) {
            return a.price < b.price ? NSOrderedDescending : a.price > b.price ? NSOrderedAscending : NSOrderedSame;
        }];
        printf("sort: byName=%s byPriceDesc=%s\n", joined(byName).UTF8String, joined(byPrice).UTF8String);
        NSArray *cheap = [items filteredArrayUsingPredicate:[NSPredicate predicateWithFormat:@"price < %d", 4]];
        NSArray *red = [items filteredArrayUsingPredicate:[NSPredicate predicateWithBlock:^BOOL(Item *i, NSDictionary *b) {
            return [i.tags containsObject:@"red"];
        }]];
        NSArray *startsWithB = [@[@"banana", @"apple", @"blueberry"] filteredArrayUsingPredicate:
                                    [NSPredicate predicateWithFormat:@"SELF BEGINSWITH %@", @"b"]];
        printf("filter: cheap=%s red=%s b=%s\n", joined(cheap).UTF8String, joined(red).UTF8String,
               joined(startsWithB).UTF8String);
        NSArray *names = [items valueForKey:@"name"];
        NSNumber *total = [items valueForKeyPath:@"@sum.price"];
        NSNumber *maxPrice = [items valueForKeyPath:@"@max.price"];
        printf("kvc: names=%s sum=%ld max=%ld\n", joined(names).UTF8String, (long)total.integerValue, (long)maxPrice.integerValue);
        /* Index sets stay single-range here: Darling's NSMutableIndexSet keeps its
         * ranges out of order once a set has more than one range (adding 3 to
         * {0,2} gives firstIndex 0, lastIndex 2, containsIndex:2 == NO). See
         * runtime/sdk/README.md. */
        NSIndexSet *pricey = [items indexesOfObjectsPassingTest:^BOOL(Item *i, NSUInteger idx, BOOL *stop) { return i.price >= 4; }];
        NSMutableIndexSet *mis = [NSMutableIndexSet indexSetWithIndexesInRange:NSMakeRange(2, 3)];
        [mis addIndex:5];
        [mis removeIndex:2];
        printf("indexset: pricey=%lu..%lu count=%lu first=%lu last=%lu has4=%d has2=%d subset=%s\n",
               (unsigned long)pricey.firstIndex, (unsigned long)pricey.lastIndex, (unsigned long)mis.count,
               (unsigned long)mis.firstIndex, (unsigned long)mis.lastIndex, [mis containsIndex:4], [mis containsIndex:2],
               joined([items objectsAtIndexes:pricey]).UTF8String);
        __block NSInteger rev = 0;
        [@[@1, @2, @3] enumerateObjectsWithOptions:NSEnumerationReverse usingBlock:^(NSNumber *o, NSUInteger i, BOOL *stop) {
            rev = rev * 10 + o.integerValue;
        }];
        NSMutableArray *edit = [@[@"a", @"b", @"c", @"d", @"e"] mutableCopy];
        [edit removeObjectsInRange:NSMakeRange(1, 2)];
        [edit insertObject:@"z" atIndex:0];
        [edit exchangeObjectAtIndex:0 withObjectAtIndex:1];
        printf("array: reverse=%ld edit=%s sub=%s idx=%lu\n", (long)rev, joined(edit).UTF8String,
               joined([edit subarrayWithRange:NSMakeRange(1, 2)]).UTF8String, (unsigned long)[edit indexOfObject:@"e"]);

        /* --- NSDictionary / NSSet */
        NSDictionary *stock = @{@"apple": @5, @"pear": @0, @"fig": @12};
        NSArray *sortedKeys = [stock keysSortedByValueUsingSelector:@selector(compare:)];
        NSSet *inStock = [stock keysOfEntriesPassingTest:^BOOL(id key, NSNumber *v, BOOL *stop) { return v.intValue > 0; }];
        printf("dict: keysByValue=%s inStock=%s\n", joined(sortedKeys).UTF8String,
               joined([inStock.allObjects sortedArrayUsingSelector:@selector(compare:)]).UTF8String);
        __block NSInteger sum = 0;
        [stock enumerateKeysAndObjectsUsingBlock:^(id k, NSNumber *v, BOOL *stop) { sum += v.integerValue; }];
        NSSet *a = [NSSet setWithArray:@[@1, @2, @3, @3]];
        NSMutableSet *b = [NSMutableSet setWithObjects:@2, @3, @4, nil];
        [b intersectSet:a];
        NSCountedSet *bag = [[NSCountedSet alloc] initWithArray:@[@"x", @"y", @"x", @"x"]];
        printf("set: sum=%ld a=%lu inter=%s bag.x=%lu has3=%d\n", (long)sum, (unsigned long)a.count,
               joined([b.allObjects sortedArrayUsingSelector:@selector(compare:)]).UTF8String,
               (unsigned long)[bag countForObject:@"x"], [a containsObject:@3]);

        /* --- regex, attributed strings, values */
        NSError *err = nil;
        NSRegularExpression *re = [NSRegularExpression regularExpressionWithPattern:@"(\\w+)@(\\w+)\\.com"
                                                                            options:NSRegularExpressionCaseInsensitive error:&err];
        NSString *mail = @"contact: Bob@Example.com, amy@test.com";
        NSArray<NSTextCheckingResult *> *ms2 = [re matchesInString:mail options:0 range:NSMakeRange(0, mail.length)];
        NSTextCheckingResult *m0 = ms2.firstObject;
        printf("regex: matches=%lu user=%s host=%s replaced=%s\n", (unsigned long)ms2.count,
               [mail substringWithRange:[m0 rangeAtIndex:1]].UTF8String, [mail substringWithRange:[m0 rangeAtIndex:2]].UTF8String,
               [re stringByReplacingMatchesInString:mail options:0 range:NSMakeRange(0, mail.length) withTemplate:@"<$1>"].UTF8String);
        NSMutableAttributedString *as = [[NSMutableAttributedString alloc] initWithString:@"Hello "];
        [as appendAttributedString:[[NSAttributedString alloc] initWithString:@"World" attributes:@{@"bold": @YES}]];
        NSRange eff;
        id bold = [as attribute:@"bold" atIndex:7 effectiveRange:&eff];
        printf("attributed: %s len=%lu bold=%d range=%s\n", as.string.UTF8String, (unsigned long)as.length,
               [bold boolValue], NSStringFromRange(eff).UTF8String);
        NSValue *rv = [NSValue valueWithRange:NSMakeRange(3, 4)];
        printf("values: range=%s union=%s null=%d\n", NSStringFromRange(rv.rangeValue).UTF8String,
               NSStringFromRange(NSUnionRange(NSMakeRange(1, 2), NSMakeRange(5, 1))).UTF8String,
               [NSNull null] == [NSNull null]);

        /* --- exceptions */
        @try {
            (void)[@[@1] objectAtIndex:5];
            printf("no exception?!\n");
        } @catch (NSException *e) {
            printf("caught: %s\n", e.name.UTF8String);
        } @finally {
            printf("finally ran\n");
        }
        @try {
            [NSException raise:NSInvalidArgumentException format:@"bad value %d", 7];
        } @catch (NSException *e) {
            printf("raised: %s reason=%s\n", e.name.UTF8String, e.reason.UTF8String);
        }
    }
    return 0;
}
