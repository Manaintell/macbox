/* fidelity gallery 4: the system font at several sizes and weights (text metrics, line heights).
 * SPDX-License-Identifier: MIT OR Apache-2.0 */
#import "fidelity_compat.h"
#include <math.h>

static CGFloat y;
static void line(NSView *parent, CGFloat size, BOOL bold, NSString *text) {
    NSFont *f = bold ? [NSFont boldSystemFontOfSize:size] : [NSFont systemFontOfSize:size];
    CGFloat h = ceil(size * 1.4);
    y -= h + 4;
    NSTextField *l = [[NSTextField alloc] initWithFrame:NSMakeRect(20, y, 500, h)];
    l.stringValue = [NSString stringWithFormat:@"%@ %g: %@", bold ? @"Bold" : @"System", size, text];
    l.editable = NO; l.selectable = NO; l.bezeled = NO; l.bordered = NO; l.drawsBackground = NO;
    l.font = f;
    [parent addSubview:l];
}

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        NSWindow *w = [[NSWindow alloc] initWithContentRect:NSMakeRect(120, 120, 540, 400)
                                                  styleMask:(NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskMiniaturizable)
                                                    backing:NSBackingStoreBuffered defer:NO];
        w.title = @"System Fonts";
        NSView *c = [w contentView];
        y = 392;
        line(c, 9, NO, @"The quick brown fox jumps");
        line(c, 11, NO, @"The quick brown fox jumps");
        line(c, 13, NO, @"The quick brown fox jumps over");
        line(c, 13, YES, @"The quick brown fox jumps over");
        line(c, 15, NO, @"Sphinx of black quartz");
        line(c, 17, NO, @"Sphinx of black quartz, judge");
        line(c, 17, YES, @"Sphinx of black quartz, judge");
        line(c, 22, NO, @"Hamburgefonstiv 0123");
        line(c, 28, YES, @"Hamburgefonstiv");
        [w makeKeyAndOrderFront:nil];
        printf("window shown\n"); fflush(stdout);
        [NSApp run];
    }
    return 0;
}
