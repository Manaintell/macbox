/* fidelity gallery 5: a table in a scroll view - header, alternating rows, a selected row and a
 * legacy (always visible) vertical scroller.
 * SPDX-License-Identifier: MIT OR Apache-2.0 */
#import "fidelity_compat.h"
#include <stdlib.h>

@interface Rows : NSObject
@end
@implementation Rows
- (NSInteger)numberOfRowsInTableView:(NSTableView *)t { return getenv("TABLE_ROWS") ? atoi(getenv("TABLE_ROWS")) : 14; }
- (id)tableView:(NSTableView *)t objectValueForTableColumn:(NSTableColumn *)c row:(NSInteger)r {
    static NSString *names[] = {@"Annual report.pages", @"Budget 2027.numbers", @"Cover letter.docx", @"Holiday photos",
        @"Invoice 1042.pdf", @"Keynote draft.key", @"Meeting notes.txt", @"Project plan.md", @"Receipts", @"Résumé.pdf",
        @"Screenshot 1.png", @"Tax return.pdf", @"Travel itinerary.pdf", @"Wedding list.txt"};
    static NSString *kinds[] = {@"Pages", @"Numbers", @"Word", @"Folder", @"PDF", @"Keynote", @"Text", @"Markdown",
        @"Folder", @"PDF", @"PNG image", @"PDF", @"PDF", @"Text"};
    if ([[c identifier] isEqual:@"name"]) return names[r % 14];
    if ([[c identifier] isEqual:@"kind"]) return kinds[r % 14];
    return [NSString stringWithFormat:@"%ld KB", (long)(r * 37 % 500 + 12)];
}
@end

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        NSWindow *w = [[NSWindow alloc] initWithContentRect:NSMakeRect(120, 120, 480, 320)
                                                  styleMask:(NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskResizable)
                                                    backing:NSBackingStoreBuffered defer:NO];
        w.title = @"Table";
        Rows *rows = [Rows new];
        NSScrollView *sv = [[NSScrollView alloc] initWithFrame:NSMakeRect(20, 20, 440, 280)];
        sv.hasVerticalScroller = YES;
        sv.borderType = NSBezelBorder;
        fidelity_setInteger(sv, "setScrollerStyle:", 0);          /* NSScrollerStyleLegacy */
        NSTableView *t = [[NSTableView alloc] initWithFrame:NSMakeRect(0, 0, 440, 280)];
        fidelity_setInteger(t, "setStyle:", 1);                    /* NSTableViewStyleFullWidth */
        NSString *ids[] = {@"name", @"kind", @"size"};
        NSString *titles[] = {@"Name", @"Kind", @"Size"};
        CGFloat widths[] = {200, 120, 80};
        for (int i = 0; i < 3; i++) {
            NSTableColumn *c = [[NSTableColumn alloc] initWithIdentifier:ids[i]];
            c.title = titles[i];
            c.width = widths[i];
            [t addTableColumn:c];
        }
        t.usesAlternatingRowBackgroundColors = YES;
        t.dataSource = (id)rows;
        sv.documentView = t;
        [[w contentView] addSubview:sv];
        [t reloadData];
        [t selectRowIndexes:[NSIndexSet indexSetWithIndex:2] byExtendingSelection:NO];
        [w makeKeyAndOrderFront:nil];
        [w makeFirstResponder:t];
        printf("window shown\n"); fflush(stdout);
        [NSApp run];
        (void)rows;
    }
    return 0;
}
