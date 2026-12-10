// appkit_test.m - GUI test for compat2's view-based NSTableView, NSTableCellView and the NSDocument
// async save. Built with runtime/scripts/mac-cc and run under Darling + Xvfb (tests/run-e2b.sh).
// Prints CHECK lines, then "RESULT PASS|FAIL n" and "MACBOX_EVENT ready"; afterwards a click on a
// row prints "MACBOX_EVENT select row=<n> value=<name>".
// Layout: window content 420x300; scroll view at (10,10) 400x280; columns "name" 260, "len" 100.
// SPDX-License-Identifier: MIT OR Apache-2.0
#import <AppKit/AppKit.h>
#if !__has_include(<AppKit/NSTableCellView.h>)
#import "MacboxCompat2AppKit.h"
#import "MacboxCompat2.h"
#endif
#include <stdio.h>
#include <unistd.h>

static int failures;
static void check(const char *name, BOOL ok) {
    printf("CHECK %-32s %s\n", name, ok ? "ok" : "FAIL");
    fflush(stdout);
    if (!ok) failures++;
}
static void emit(NSString *s) { printf("MACBOX_EVENT %s\n", s.UTF8String); fflush(stdout); }

@interface TextDoc : NSDocument
@property (copy) NSString *text;
@end
@implementation TextDoc
- (NSData *)dataOfType:(NSString *)type error:(NSError **)err { return [self.text dataUsingEncoding:NSUTF8StringEncoding]; }
- (BOOL)readFromData:(NSData *)d ofType:(NSString *)type error:(NSError **)err { return YES; }
@end

@interface App : NSObject <NSApplicationDelegate, NSTableViewDataSource, NSTableViewDelegate>
@property (strong) NSWindow *window;
@property (strong) NSTableView *table;
@property (strong) NSMutableArray<NSString *> *items;
@property int created, reused, lenCreated;
@property BOOL docCalled;
@property BOOL mainQueueOK;
@end

@implementation App
- (NSImage *)swatch:(NSInteger)row {
    NSArray *colors = @[ NSColor.redColor, NSColor.orangeColor, NSColor.yellowColor, NSColor.greenColor, NSColor.blueColor, NSColor.purpleColor, NSColor.brownColor ];
    NSImage *img = [[NSImage alloc] initWithSize:NSMakeSize(14, 14)];
    [img lockFocus];
    [(NSColor *)colors[(NSUInteger)row % colors.count] setFill];
    NSRectFill(NSMakeRect(0, 0, 14, 14));
    [img unlockFocus];
    return img;
}

- (NSInteger)numberOfRowsInTableView:(NSTableView *)tv { return (NSInteger)self.items.count; }

- (NSView *)tableView:(NSTableView *)tv viewForTableColumn:(NSTableColumn *)col row:(NSInteger)row {
    NSString *item = self.items[(NSUInteger)row];
    if ([col.identifier isEqualToString:@"name"]) {
        NSTableCellView *cv = [tv makeViewWithIdentifier:@"NameCell" owner:self];
        if (!cv) {
            self.created++;
            cv = [[NSTableCellView alloc] initWithFrame:NSMakeRect(0, 0, col.width, 18)];
            cv.identifier = @"NameCell";
            NSImageView *iv = [[NSImageView alloc] initWithFrame:NSMakeRect(2, 2, 14, 14)];
            NSTextField *tf = [[NSTextField alloc] initWithFrame:NSMakeRect(22, 0, col.width - 24, 17)];
            tf.bezeled = NO; tf.drawsBackground = NO; tf.editable = NO; tf.selectable = NO;
            [cv addSubview:iv];
            [cv addSubview:tf];
            cv.imageView = iv;
            cv.textField = tf;
        } else self.reused++;
        cv.textField.stringValue = item;
        cv.imageView.image = [self swatch:row];
        return cv;
    }
    NSTextField *len = [tv makeViewWithIdentifier:@"LenCell" owner:self];
    if (!len) {
        self.lenCreated++;
        len = [[NSTextField alloc] initWithFrame:NSMakeRect(0, 0, col.width, 17)];
        len.identifier = @"LenCell";
        len.bezeled = NO; len.drawsBackground = NO; len.editable = NO;
    }
    len.stringValue = [NSString stringWithFormat:@"%lu", (unsigned long)item.length];
    return len;
}

- (void)tableViewSelectionDidChange:(NSNotification *)n {
    NSInteger r = self.table.selectedRow;
    emit([NSString stringWithFormat:@"select row=%ld value=%@", (long)r, r >= 0 ? self.items[(NSUInteger)r] : @""]);
}

- (void)applicationDidFinishLaunching:(NSNotification *)n {
    self.items = [@[ @"Apple", @"Banana", @"Cherry", @"Date", @"Elderberry", @"Fig" ] mutableCopy];
    self.window = [[NSWindow alloc] initWithContentRect:NSMakeRect(120, 120, 420, 300)
                                              styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable
                                                backing:NSBackingStoreBuffered defer:NO];
    self.window.title = @"compat2 AppKit test";
    NSScrollView *sv = [[NSScrollView alloc] initWithFrame:NSMakeRect(10, 10, 400, 280)];
    sv.hasVerticalScroller = YES;
    self.table = [[NSTableView alloc] initWithFrame:sv.bounds];
    NSTableColumn *c1 = [[NSTableColumn alloc] initWithIdentifier:@"name"];
    c1.width = 260;
    [[c1 headerCell] setStringValue:@"Fruit"];
    NSTableColumn *c2 = [[NSTableColumn alloc] initWithIdentifier:@"len"];
    c2.width = 100;
    [[c2 headerCell] setStringValue:@"Length"];
    [self.table addTableColumn:c1];
    [self.table addTableColumn:c2];
    self.table.rowHeight = 20;
    self.table.dataSource = self;
    self.table.delegate = self;
    sv.documentView = self.table;
    [self.window.contentView addSubview:sv];
    [self.window makeKeyAndOrderFront:nil];
    [NSTimer scheduledTimerWithTimeInterval:1.0 target:self selector:@selector(afterFirstDraw:) userInfo:nil repeats:NO];
}

- (void)afterFirstDraw:(NSTimer *)t {
    [self.table displayIfNeeded];
    check("cell-views-created", self.created == 6 && self.lenCreated == 6);
    NSTableCellView *cv = [self.table viewAtColumn:0 row:2 makeIfNecessary:NO];
    check("viewAtColumn-is-cell-view", [cv isKindOfClass:[NSTableCellView class]]);
    check("cell-view-text", [cv.textField.stringValue isEqualToString:@"Cherry"]);
    check("cell-view-image", cv.imageView.image != nil);
    check("cell-view-in-table", cv.superview == self.table);
    check("cell-view-frame", NSEqualRects(cv.frame, [self.table frameOfCellAtColumn:0 row:2]));
    printf("INFO row2 frame=%s\n", NSStringFromRect(cv.frame).UTF8String);
    NSTableCellView *cv3 = [self.table viewAtColumn:0 row:3 makeIfNecessary:NO];
    check("rowForView", [self.table rowForView:cv3.textField] == 3 && [self.table columnForView:cv3.textField] == 0);
    NSTextField *len1 = [self.table viewAtColumn:1 row:1 makeIfNecessary:NO];
    check("second-column-view", [len1.stringValue isEqualToString:@"6"]);
    check("unknown-selector-raises", ({
              BOOL raised = NO;
              @try { [cv performSelector:NSSelectorFromString(@"compat2NoSuchMethod")]; } @catch (NSException *e) { raised = YES; }
              raised;
          }));
    [self.items addObject:@"Grape"];
    [self.table reloadData];
    [NSTimer scheduledTimerWithTimeInterval:0.6 target:self selector:@selector(afterReload:) userInfo:nil repeats:NO];
}

- (void)afterReload:(NSTimer *)t {
    [self.table displayIfNeeded];
    printf("INFO created=%d reused=%d\n", self.created, self.reused);
    check("reload-reuses-views", self.reused >= 6 && self.created == 7);
    NSTableCellView *g = [self.table viewAtColumn:0 row:6 makeIfNecessary:NO];
    check("reload-new-row", [g.textField.stringValue isEqualToString:@"Grape"]);
    // NSDocument async save
    TextDoc *doc = [TextDoc new];
    doc.text = @"hello compat2";
    NSURL *url = [NSURL fileURLWithPath:[NSTemporaryDirectory() stringByAppendingPathComponent:[NSString stringWithFormat:@"compat2-doc-%d.txt", getpid()]]];
    [doc saveToURL:url ofType:@"public.plain-text" forSaveOperation:NSSaveAsOperation completionHandler:^(NSError *e) {
        self.docCalled = YES;
        NSString *back = [NSString stringWithContentsOfURL:url encoding:NSUTF8StringEncoding error:nil];
        check("document-save-completion", e == nil && [back isEqualToString:@"hello compat2"]);
        check("document-fileURL", [doc.fileURL.path isEqualToString:url.path]);
        [[NSFileManager defaultManager] removeItemAtURL:url error:nil];
    }];
    // NSURLSession delivering to the main queue under the AppKit run loop (needs tests/httpserver.py on 8766)
    NSURLSession *ms = [NSURLSession sessionWithConfiguration:[NSURLSessionConfiguration ephemeralSessionConfiguration]
                                                     delegate:nil delegateQueue:[NSOperationQueue mainQueue]];
    [[ms dataTaskWithURL:[NSURL URLWithString:@"http://127.0.0.1:8766/api/items"]
       completionHandler:^(NSData *d, NSURLResponse *r, NSError *e) {
           self.mainQueueOK = [NSThread isMainThread] && [(NSHTTPURLResponse *)r statusCode] == 200 && d.length > 0;
       }] resume];
    [NSTimer scheduledTimerWithTimeInterval:1.0 target:self selector:@selector(finish:) userInfo:nil repeats:NO];
}

- (void)finish:(NSTimer *)t {
    check("document-handler-called", self.docCalled);
    check("urlsession-main-queue-delivery", self.mainQueueOK);
    if (failures) printf("RESULT FAIL %d\n", failures); else printf("RESULT PASS\n");
    emit([NSString stringWithFormat:@"ready rows=%ld", (long)self.table.numberOfRows]);
}
@end

int main(int argc, const char *argv[]) {
    setvbuf(stdout, NULL, _IOLBF, 0);
    @autoreleasepool {
        NSApplication *app = [NSApplication sharedApplication];
        App *d = [App new];
        app.delegate = d;
        [app run];
    }
    return 0;
}
