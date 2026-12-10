// 12-objc-plist-persist: the persistence APIs small Mac apps use instead of a database:
// NSUserDefaults (custom suite), NSPropertyListSerialization (XML and binary), writing an
// NSDictionary plist, NSKeyedArchiver/Unarchiver with NSSecureCoding, and a second process
// run (argv[1] == "verify") that reads the values back. Ends with "RESULT PASS"/"RESULT FAIL n".
#import <Foundation/Foundation.h>

static int failures = 0;
static void check(NSString *name, BOOL ok) {
    printf("CHECK %-28s %s\n", name.UTF8String, ok ? "ok" : "FAIL");
    if (!ok) failures++;
}

@interface Bookmark : NSObject <NSSecureCoding>
@property (copy) NSString *title;
@property (copy) NSURL *url;
@property (assign) NSInteger visits;
@end
@implementation Bookmark
+ (BOOL)supportsSecureCoding { return YES; }
- (void)encodeWithCoder:(NSCoder *)c {
    [c encodeObject:self.title forKey:@"title"];
    [c encodeObject:self.url forKey:@"url"];
    [c encodeInteger:self.visits forKey:@"visits"];
}
- (instancetype)initWithCoder:(NSCoder *)c {
    if ((self = [super init])) {
        _title = [c decodeObjectOfClass:[NSString class] forKey:@"title"];
        _url = [c decodeObjectOfClass:[NSURL class] forKey:@"url"];
        _visits = [c decodeIntegerForKey:@"visits"];
    }
    return self;
}
@end

int main(int argc, const char *argv[]) {
    @autoreleasepool {
        BOOL verifyOnly = argc > 1 && strcmp(argv[1], "verify") == 0;
        printf("12-objc-plist-persist mode=%s\n", verifyOnly ? "verify" : "write");
        NSString *suite = @"dev.macbox.realapps.persist";
        NSUserDefaults *ud = [[NSUserDefaults alloc] initWithSuiteName:suite];
        NSString *dir = [NSTemporaryDirectory() stringByAppendingPathComponent:@"realapps-persist"];
        NSString *plistPath = [dir stringByAppendingPathComponent:@"settings.plist"];
        NSString *archivePath = [dir stringByAppendingPathComponent:@"bookmarks.archive"];
        NSError *err = nil;

        if (!verifyOnly) {
            [[NSFileManager defaultManager] createDirectoryAtPath:dir withIntermediateDirectories:YES attributes:nil error:nil];
            [ud setInteger:42 forKey:@"launchCount"];
            [ud setObject:@[ @"a", @"b" ] forKey:@"recent"];
            [ud setBool:YES forKey:@"darkMode"];
            check(@"userdefaults-synchronize", [ud synchronize]);
            check(@"userdefaults-readback", [ud integerForKey:@"launchCount"] == 42 && [ud boolForKey:@"darkMode"]);

            NSDictionary *settings = @{ @"name" : @"RealApps", @"size" : @{ @"w" : @800, @"h" : @600 }, @"created" : [NSDate dateWithTimeIntervalSince1970:1e9], @"blob" : [@"xyz" dataUsingEncoding:NSUTF8StringEncoding] };
            NSData *xml = [NSPropertyListSerialization dataWithPropertyList:settings format:NSPropertyListXMLFormat_v1_0 options:0 error:&err];
            check(@"plist-xml-encode", xml && [[[NSString alloc] initWithData:xml encoding:NSUTF8StringEncoding] containsString:@"<key>name</key>"]);
            NSData *bin = [NSPropertyListSerialization dataWithPropertyList:settings format:NSPropertyListBinaryFormat_v1_0 options:0 error:&err];
            check(@"plist-binary-encode", bin.length > 8 && memcmp(bin.bytes, "bplist00", 8) == 0);
            NSPropertyListFormat fmt = 0;
            NSDictionary *fromBin = [NSPropertyListSerialization propertyListWithData:bin options:0 format:&fmt error:&err];
            check(@"plist-binary-decode", fmt == NSPropertyListBinaryFormat_v1_0 && [fromBin isEqualToDictionary:settings]);
            check(@"dictionary-writeToURL", [settings writeToURL:[NSURL fileURLWithPath:plistPath] error:&err]);

            Bookmark *b = [Bookmark new];
            b.title = @"swift.org"; b.url = [NSURL URLWithString:@"https://swift.org"]; b.visits = 7;
            NSData *arch = [NSKeyedArchiver archivedDataWithRootObject:@[ b ] requiringSecureCoding:YES error:&err];
            check(@"keyedarchiver", arch != nil && err == nil);
            check(@"archive-write", [arch writeToFile:archivePath atomically:YES]);
        }

        // verify (also runs at the end of write mode)
        NSDictionary *loaded = [NSDictionary dictionaryWithContentsOfURL:[NSURL fileURLWithPath:plistPath] error:&err];
        check(@"plist-file-read", [loaded[@"size"][@"w"] isEqual:@800] && [loaded[@"blob"] length] == 3);
        NSData *arch2 = [NSData dataWithContentsOfFile:archivePath];
        NSSet *classes = [NSSet setWithObjects:[NSArray class], [Bookmark class], nil];
        NSArray *bms = arch2 ? [NSKeyedUnarchiver unarchivedObjectOfClasses:classes fromData:arch2 error:&err] : nil;
        Bookmark *b0 = bms.firstObject;
        check(@"keyedunarchiver", [b0.title isEqualToString:@"swift.org"] && b0.visits == 7 && [b0.url.host isEqualToString:@"swift.org"]);
        NSUserDefaults *ud2 = [[NSUserDefaults alloc] initWithSuiteName:suite];
        check(@"userdefaults-persisted", [ud2 integerForKey:@"launchCount"] == 42 && [[ud2 arrayForKey:@"recent"] count] == 2);
        if (failures) printf("RESULT FAIL %d\n", failures); else printf("RESULT PASS\n");
    }
    return failures ? 1 : 0;
}
