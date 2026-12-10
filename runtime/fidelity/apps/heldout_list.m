/* HELD-OUT app 2 (never used for tuning the theme): a small contacts list - a search-style field,
 * a two-column table with alternating rows in a scroll view, +/- buttons and a count label.
 * SPDX-License-Identifier: MIT OR Apache-2.0 */
#import "fidelity_compat.h"

@interface People : NSObject
@end
@implementation People
- (NSInteger)numberOfRowsInTableView:(NSTableView *)t { return 9; }
- (id)tableView:(NSTableView *)t objectValueForTableColumn:(NSTableColumn *)c row:(NSInteger)r {
    static NSString *n[] = {@"Ada Lovelace", @"Alan Turing", @"Barbara Liskov", @"Edsger Dijkstra", @"Grace Hopper",
        @"Ken Thompson", @"Margaret Hamilton", @"Radia Perlman", @"Tim Berners-Lee"};
    static NSString *e[] = {@"ada@example.org", @"alan@example.org", @"barbara@example.org", @"edsger@example.org",
        @"grace@example.org", @"ken@example.org", @"margaret@example.org", @"radia@example.org", @"tim@example.org"};
    return [[c identifier] isEqual:@"n"] ? n[r] : e[r];
}
@end

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        NSWindow *w = [[NSWindow alloc] initWithContentRect:NSMakeRect(140, 140, 440, 360)
                                                  styleMask:(NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable)
                                                    backing:NSBackingStoreBuffered defer:NO];
        w.title = @"Contacts";
        NSView *c = [w contentView];
        NSTextField *search = [[NSTextField alloc] initWithFrame:NSMakeRect(20, 316, 400, 24)];
        search.placeholderString = @"Search";
        [c addSubview:search];
        People *p = [People new];
        NSScrollView *sv = [[NSScrollView alloc] initWithFrame:NSMakeRect(20, 52, 400, 252)];
        sv.hasVerticalScroller = YES;
        sv.borderType = NSBezelBorder;
        fidelity_setInteger(sv, "setScrollerStyle:", 0);
        NSTableView *t = [[NSTableView alloc] initWithFrame:NSMakeRect(0, 0, 400, 252)];
        fidelity_setInteger(t, "setStyle:", 1);
        NSTableColumn *a = [[NSTableColumn alloc] initWithIdentifier:@"n"]; a.title = @"Name"; a.width = 170; [t addTableColumn:a];
        NSTableColumn *b = [[NSTableColumn alloc] initWithIdentifier:@"e"]; b.title = @"Email"; b.width = 200; [t addTableColumn:b];
        t.usesAlternatingRowBackgroundColors = YES;
        t.dataSource = (id)p;
        sv.documentView = t;
        [c addSubview:sv];
        [t reloadData];
        NSButton *plus = [[NSButton alloc] initWithFrame:NSMakeRect(20, 20, 24, 22)];
        plus.title = @"+"; plus.bezelStyle = NSBezelStyleSmallSquare; [c addSubview:plus];
        NSButton *minus = [[NSButton alloc] initWithFrame:NSMakeRect(44, 20, 24, 22)];
        minus.title = @"−"; minus.bezelStyle = NSBezelStyleSmallSquare; [c addSubview:minus];
        NSTextField *count = [[NSTextField alloc] initWithFrame:NSMakeRect(300, 22, 120, 18)];
        count.stringValue = @"9 contacts"; count.editable = NO; count.bezeled = NO; count.drawsBackground = NO;
        count.alignment = NSTextAlignmentRight; count.font = [NSFont systemFontOfSize:11];
        [c addSubview:count];
        [w makeKeyAndOrderFront:nil];
        [w makeFirstResponder:t];
        printf("window shown\n"); fflush(stdout);
        [NSApp run];
        (void)p;
    }
    return 0;
}
