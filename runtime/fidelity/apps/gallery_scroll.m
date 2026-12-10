/* fidelity gallery 7: a text view in a bordered scroll view with a legacy vertical scroller,
 * scrolled to the top, plus a horizontal+vertical scroll view.
 * SPDX-License-Identifier: MIT OR Apache-2.0 */
#import "fidelity_compat.h"

static NSScrollView *textScroll(NSRect f, BOOL horizontal, NSString *text) {
    NSScrollView *sv = [[NSScrollView alloc] initWithFrame:f];
    sv.hasVerticalScroller = YES;
    sv.hasHorizontalScroller = horizontal;
    sv.borderType = NSBezelBorder;
    fidelity_setInteger(sv, "setScrollerStyle:", 0);          /* NSScrollerStyleLegacy */
    NSSize cs = [sv contentSize];
    NSTextView *tv = [[NSTextView alloc] initWithFrame:NSMakeRect(0, 0, horizontal ? 900 : cs.width, cs.height)];
    tv.string = text;
    tv.font = [NSFont systemFontOfSize:13];
    if (horizontal) {
        fidelity_setInteger(tv, "setHorizontallyResizable:", 1);
        id tc = ((id (*)(id, SEL))objc_msgSend)(tv, sel_registerName("textContainer"));
        ((void (*)(id, SEL, NSSize))objc_msgSend)(tc, sel_registerName("setContainerSize:"), NSMakeSize(1e6, 1e6));
        fidelity_setInteger(tc, "setWidthTracksTextView:", 0);
    }
    sv.documentView = tv;
    return sv;
}

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        NSWindow *w = [[NSWindow alloc] initWithContentRect:NSMakeRect(120, 120, 480, 340)
                                                  styleMask:(NSWindowStyleMaskTitled | NSWindowStyleMaskClosable)
                                                    backing:NSBackingStoreBuffered defer:NO];
        w.title = @"Scrolling";
        NSMutableString *s = [NSMutableString string];
        for (int i = 1; i <= 40; i++) [s appendFormat:@"Line %d of a long document that needs a scroll bar.\n", i];
        [[w contentView] addSubview:textScroll(NSMakeRect(20, 180, 440, 140), NO, s)];
        NSMutableString *wide = [NSMutableString string];
        for (int i = 1; i <= 30; i++) [wide appendFormat:@"Row %02d  |  a very wide line that keeps going past the right edge of the view, and further still\n", i];
        [[w contentView] addSubview:textScroll(NSMakeRect(20, 20, 440, 140), YES, wide)];
        [w makeKeyAndOrderFront:nil];
        printf("window shown\n"); fflush(stdout);
        [NSApp run];
    }
    return 0;
}
