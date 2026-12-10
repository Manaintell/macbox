/* fidelity gallery 6: a tab view with three tabs (first selected) and some content.
 * SPDX-License-Identifier: MIT OR Apache-2.0 */
#import "fidelity_compat.h"

static NSView *pane(NSString *text) {
    NSView *v = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 400, 200)];
    NSTextField *l = [[NSTextField alloc] initWithFrame:NSMakeRect(20, 140, 360, 20)];
    l.stringValue = text; l.editable = NO; l.selectable = NO; l.bezeled = NO; l.bordered = NO; l.drawsBackground = NO;
    l.font = [NSFont systemFontOfSize:13];
    [v addSubview:l];
    NSButton *b = [[NSButton alloc] initWithFrame:NSMakeRect(20, 100, 250, 20)];
    [b setButtonType:NSButtonTypeSwitch];
    b.title = @"Show advanced options";
    [v addSubview:b];
    return v;
}

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        NSWindow *w = [[NSWindow alloc] initWithContentRect:NSMakeRect(120, 120, 480, 300)
                                                  styleMask:(NSWindowStyleMaskTitled | NSWindowStyleMaskClosable)
                                                    backing:NSBackingStoreBuffered defer:NO];
        w.title = @"Tabs";
        NSTabView *tv = [[NSTabView alloc] initWithFrame:NSMakeRect(20, 20, 440, 260)];
        NSString *labels[] = {@"General", @"Appearance", @"Advanced"};
        for (int i = 0; i < 3; i++) {
            NSTabViewItem *it = [[NSTabViewItem alloc] initWithIdentifier:labels[i]];
            it.label = labels[i];
            it.view = pane([NSString stringWithFormat:@"%@ settings", labels[i]]);
            [tv addTabViewItem:it];
        }
        [tv selectTabViewItemAtIndex:0];
        [[w contentView] addSubview:tv];
        [w makeKeyAndOrderFront:nil];
        printf("window shown\n"); fflush(stdout);
        [NSApp run];
    }
    return 0;
}
