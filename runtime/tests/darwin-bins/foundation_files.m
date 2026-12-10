/* macbox darwin-bins sample app: persistence code a typical small macOS app
 * contains -- NSFileManager, NSData, NSURL, NSJSONSerialization,
 * NSUserDefaults, NSError, formatters, calendar, NSUUID, NSProcessInfo.
 * Build: mac-cc -fobjc-arc -framework Foundation -o foundation_files foundation_files.m
 * SPDX-License-Identifier: MIT OR Apache-2.0 */
#import <Foundation/Foundation.h>

int main(int argc, const char **argv) {
    @autoreleasepool {
        NSFileManager *fm = [NSFileManager defaultManager];
        NSString *root = [NSTemporaryDirectory() stringByAppendingPathComponent:
                             [NSString stringWithFormat:@"macbox-files-%d", [NSProcessInfo processInfo].processIdentifier]];
        NSError *err = nil;
        [fm removeItemAtPath:root error:nil];

        /* --- directories and files */
        BOOL ok = [fm createDirectoryAtPath:[root stringByAppendingPathComponent:@"docs/notes"]
                withIntermediateDirectories:YES attributes:nil error:&err];
        printf("mkdir -p: %d err=%s\n", ok, err ? "yes" : "no");
        NSString *notes = [root stringByAppendingPathComponent:@"docs/notes/todo.txt"];
        ok = [@"buy milk\nwrite tests\n" writeToFile:notes atomically:YES encoding:NSUTF8StringEncoding error:&err];
        NSString *back = [NSString stringWithContentsOfFile:notes encoding:NSUTF8StringEncoding error:&err];
        printf("write+read: %d lines=%lu\n", ok, (unsigned long)[back componentsSeparatedByString:@"\n"].count - 1);
        NSDictionary *attrs = [fm attributesOfItemAtPath:notes error:&err];
        printf("attributes: size=%llu type=%s\n", attrs.fileSize, [attrs.fileType isEqualToString:NSFileTypeRegular] ? "regular" : "other");
        BOOL isDir = NO;
        printf("exists: file=%d dir=%d isDir=%d missing=%d\n", [fm fileExistsAtPath:notes],
               [fm fileExistsAtPath:[root stringByAppendingPathComponent:@"docs"] isDirectory:&isDir], isDir,
               [fm fileExistsAtPath:[root stringByAppendingPathComponent:@"nope"]]);
        NSString *copy = [root stringByAppendingPathComponent:@"docs/copy.txt"];
        ok = [fm copyItemAtPath:notes toPath:copy error:&err];
        NSString *moved = [root stringByAppendingPathComponent:@"docs/moved.txt"];
        ok = ok && [fm moveItemAtPath:copy toPath:moved error:&err];
        NSArray *listing = [[fm contentsOfDirectoryAtPath:[root stringByAppendingPathComponent:@"docs"] error:&err]
                               sortedArrayUsingSelector:@selector(compare:)];
        printf("copy+move: %d listing=%s\n", ok, [[listing componentsJoinedByString:@","] UTF8String]);
        /* Not printed: Darling's -subpathsOfDirectoryAtPath: returns bare names
         * ("todo.txt") instead of paths relative to root ("docs/notes/todo.txt"),
         * and a failed remove reports NSPOSIXErrorDomain/ENOENT where macOS reports
         * NSCocoaErrorDomain/NSFileNoSuchFileError. See runtime/sdk/README.md. */
        NSUInteger nsub = [fm subpathsOfDirectoryAtPath:root error:&err].count;
        ok = [fm removeItemAtPath:[root stringByAppendingPathComponent:@"docs/nothing"] error:&err];
        printf("subpaths: %lu remove missing: %d error=%d\n", (unsigned long)nsub, ok, err != nil);
        err = nil;

        /* --- NSURL + NSData */
        NSURL *dirURL = [NSURL fileURLWithPath:root isDirectory:YES];
        NSURL *bin = [dirURL URLByAppendingPathComponent:@"blob.bin"];
        unsigned char raw[] = {0, 1, 2, 250, 251, 252, 'm', 'b'};
        NSData *data = [NSData dataWithBytes:raw length:sizeof raw];
        ok = [data writeToURL:bin options:NSDataWritingAtomic error:&err];
        NSData *readBack = [NSData dataWithContentsOfURL:bin];
        printf("url: file=%d last=%s ext=%s write=%d equal=%d\n", bin.isFileURL, bin.lastPathComponent.UTF8String,
               bin.pathExtension.UTF8String, ok, [readBack isEqualToData:data]);
        NSString *b64 = [data base64EncodedStringWithOptions:0];
        NSData *unb64 = [[NSData alloc] initWithBase64EncodedString:b64 options:0];
        printf("base64: %s roundtrip=%d sub=%lu\n", b64.UTF8String, [unb64 isEqualToData:data],
               (unsigned long)[data subdataWithRange:NSMakeRange(2, 3)].length);
        NSURL *web = [NSURL URLWithString:@"https://example.com:8443/api/v1/items?id=7&sort=asc#top"];
        printf("web url: scheme=%s host=%s port=%d path=%s query=%s fragment=%s\n", web.scheme.UTF8String, web.host.UTF8String,
               web.port.intValue, web.path.UTF8String, web.query.UTF8String, web.fragment.UTF8String);

        /* --- JSON */
        NSDictionary *model = @{@"name": @"macbox", @"version": @3, @"ratio": @0.5, @"enabled": @YES,
                                @"tags": @[@"mac", @"linux"], @"owner": [NSNull null]};
        NSData *json = [NSJSONSerialization dataWithJSONObject:model options:NSJSONWritingSortedKeys error:&err];
        /* Darling ignores NSJSONWritingSortedKeys, so compare the round trip rather than the text. */
        NSDictionary *again = [NSJSONSerialization JSONObjectWithData:json options:0 error:&err];
        printf("json: valid=%d roundtrip=%d keys=%s\n", [NSJSONSerialization isValidJSONObject:model], [again isEqual:model],
               [[[again.allKeys sortedArrayUsingSelector:@selector(compare:)] componentsJoinedByString:@","] UTF8String]);
        NSString *jsonPath = [root stringByAppendingPathComponent:@"model.json"];
        [json writeToFile:jsonPath atomically:YES];
        NSMutableDictionary *parsed = [NSJSONSerialization JSONObjectWithData:[NSData dataWithContentsOfFile:jsonPath]
                                                                      options:NSJSONReadingMutableContainers error:&err];
        parsed[@"version"] = @([parsed[@"version"] intValue] + 1);
        [parsed[@"tags"] addObject:@"darling"];
        printf("json parsed: version=%d tags=%s owner-null=%d enabled=%d\n", [parsed[@"version"] intValue],
               [[parsed[@"tags"] componentsJoinedByString:@"/"] UTF8String], parsed[@"owner"] == [NSNull null],
               [parsed[@"enabled"] boolValue]);
        id bad = [NSJSONSerialization JSONObjectWithData:[@"{oops" dataUsingEncoding:NSUTF8StringEncoding] options:0 error:&err];
        printf("json bad: nil=%d error=%d\n", bad == nil, err != nil);
        err = nil;

        /* --- NSUserDefaults */
        NSString *suite = @"org.macbox.tests.foundation-files";
        NSUserDefaults *defs = [[NSUserDefaults alloc] initWithSuiteName:suite];
        [defs removePersistentDomainForName:suite];
        [defs registerDefaults:@{@"launchCount": @0, @"theme": @"light"}];
        NSInteger launches = [defs integerForKey:@"launchCount"] + 1;
        [defs setInteger:launches forKey:@"launchCount"];
        [defs setBool:YES forKey:@"onboarded"];
        [defs setDouble:2.5 forKey:@"zoom"];
        [defs setObject:@[@"recent1", @"recent2"] forKey:@"recents"];
        [defs setObject:@{@"w": @800} forKey:@"window"];
        [defs synchronize];
        printf("defaults: launches=%ld onboarded=%d zoom=%.1f theme=%s recents=%lu window.w=%d missing=%d\n",
               (long)[defs integerForKey:@"launchCount"], [defs boolForKey:@"onboarded"], [defs doubleForKey:@"zoom"],
               [[defs stringForKey:@"theme"] UTF8String], (unsigned long)[defs arrayForKey:@"recents"].count,
               [[defs dictionaryForKey:@"window"][@"w"] intValue], [defs objectForKey:@"nope"] == nil);
        [defs removeObjectForKey:@"zoom"];
        printf("defaults removed: zoom=%.1f\n", [defs doubleForKey:@"zoom"]);
        [defs removePersistentDomainForName:suite];
        [[NSUserDefaults standardUserDefaults] setObject:@"v" forKey:@"macboxTmpKey"];
        printf("standard defaults: %s\n", [[[NSUserDefaults standardUserDefaults] stringForKey:@"macboxTmpKey"] UTF8String]);
        [[NSUserDefaults standardUserDefaults] removeObjectForKey:@"macboxTmpKey"];

        /* --- dates and formatters (fixed locale and time zone so the output is stable) */
        NSDate *date = [NSDate dateWithTimeIntervalSince1970:1700000000]; /* 2023-11-14 22:13:20 UTC */
        NSDateFormatter *df = [NSDateFormatter new];
        df.locale = [NSLocale localeWithLocaleIdentifier:@"en_US_POSIX"];
        df.timeZone = [NSTimeZone timeZoneForSecondsFromGMT:0];
        df.dateFormat = @"yyyy-MM-dd'T'HH:mm:ss'Z'";
        NSString *iso = [df stringFromDate:date];
        printf("date: %s parsed-equal=%d\n", iso.UTF8String, [[df dateFromString:iso] isEqualToDate:date]);
        /* Darling's NSCalendarIdentifierGregorian holds the wrong string, so
         * -initWithCalendarIdentifier: with it returns nil; use the current (Gregorian) calendar. */
        NSCalendar *cal = [NSCalendar currentCalendar];
        cal.timeZone = [NSTimeZone timeZoneForSecondsFromGMT:0];
        NSDateComponents *c = [cal components:NSCalendarUnitYear | NSCalendarUnitMonth | NSCalendarUnitDay | NSCalendarUnitHour |
                                              NSCalendarUnitMinute | NSCalendarUnitSecond | NSCalendarUnitWeekday fromDate:date];
        NSDate *plus = [cal dateByAddingUnit:NSCalendarUnitDay value:20 toDate:date options:0];
        printf("calendar: %ld-%02ld-%02ld %02ld:%02ld:%02ld weekday=%ld month+20d=%ld startOfDay=%s\n", (long)c.year, (long)c.month,
               (long)c.day, (long)c.hour, (long)c.minute, (long)c.second, (long)c.weekday, (long)[cal component:NSCalendarUnitMonth fromDate:plus],
               [df stringFromDate:[cal startOfDayForDate:date]].UTF8String);
        NSDateFormatter *styled = [NSDateFormatter new];
        styled.locale = [NSLocale localeWithLocaleIdentifier:@"en_US"];
        styled.timeZone = df.timeZone;
        NSMutableArray *styles = [NSMutableArray array];
        for (NSDateFormatterStyle st = NSDateFormatterShortStyle; st <= NSDateFormatterFullStyle; st++) {
            styled.dateStyle = st;
            [styles addObject:[styled stringFromDate:date]];
        }
        printf("date styles: %s\n", [[styles componentsJoinedByString:@" | "] UTF8String]);
        NSNumberFormatter *nf = [NSNumberFormatter new];
        nf.locale = [NSLocale localeWithLocaleIdentifier:@"en_US"];
        nf.numberStyle = NSNumberFormatterDecimalStyle;
        nf.maximumFractionDigits = 2;
        NSString *dec = [nf stringFromNumber:@1234567.891];
        nf.numberStyle = NSNumberFormatterPercentStyle;
        printf("number: decimal=%s percent=%s parsed=%.1f\n", dec.UTF8String, [nf stringFromNumber:@0.25].UTF8String,
               [[nf numberFromString:@"50%"] doubleValue]);
        nf.numberStyle = NSNumberFormatterCurrencyStyle;
        NSString *cur = [nf stringFromNumber:@1234.5];
        nf.numberStyle = NSNumberFormatterScientificStyle;
        NSString *sci = [nf stringFromNumber:@12345];
        nf.numberStyle = NSNumberFormatterSpellOutStyle;
        printf("number styles: currency=%s scientific=%s spellout=%s\n", cur.UTF8String, sci.UTF8String,
               [nf stringFromNumber:@42].UTF8String);
        printf("interval: %.0f later=%d\n", [plus timeIntervalSinceDate:date], [[date laterDate:plus] isEqualToDate:plus]);

        /* --- identity and environment */
        NSUUID *u = [NSUUID UUID];
        NSUUID *u2 = [[NSUUID alloc] initWithUUIDString:u.UUIDString];
        printf("uuid: len=%lu roundtrip=%d\n", (unsigned long)u.UUIDString.length, [u isEqual:u2]);
        NSProcessInfo *pi = [NSProcessInfo processInfo];
        printf("process: args>=1:%d cpus>0:%d pid>0:%d bundle-path=%d\n", pi.arguments.count >= 1, pi.processorCount > 0,
               pi.processIdentifier > 0, [NSBundle mainBundle].bundlePath.length > 0);

        ok = [fm removeItemAtPath:root error:&err];
        printf("cleanup: %d gone=%d\n", ok, ![fm fileExistsAtPath:root]);
    }
    return 0;
}
