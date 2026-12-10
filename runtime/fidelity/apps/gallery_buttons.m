/* fidelity gallery 1: push buttons in every common bezel style, default and disabled states.
 * SPDX-License-Identifier: MIT OR Apache-2.0
 * Build (Mac):   clang -fobjc-arc -framework AppKit gallery_buttons.m ../harness/fidelity_capture.m
 * Build (Linux): runtime/scripts/mac-cc -fobjc-arc -framework AppKit gallery_buttons.m ../harness/fidelity_capture.m */
#import "fidelity_compat.h"

static NSButton *button(NSView *parent, NSString *title, NSBezelStyle style, NSRect frame) {
    NSButton *b = [[NSButton alloc] initWithFrame:frame];
    b.title = title;
    [b setButtonType:NSButtonTypeMomentaryPushIn];
    b.bezelStyle = style;
    [parent addSubview:b];
    return b;
}

static void label(NSView *parent, NSString *s, NSRect f) {
    NSTextField *l = [[NSTextField alloc] initWithFrame:f];
    l.stringValue = s; l.editable = NO; l.selectable = NO; l.bezeled = NO; l.bordered = NO;
    l.drawsBackground = NO; l.font = [NSFont systemFontOfSize:13];
    [parent addSubview:l];
}

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        NSWindow *w = [[NSWindow alloc] initWithContentRect:NSMakeRect(120, 120, 480, 340)
                                                  styleMask:(NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskMiniaturizable)
                                                    backing:NSBackingStoreBuffered defer:NO];
        w.title = @"Buttons";
        NSView *c = [w contentView];

        label(c, @"Push (rounded)", NSMakeRect(20, 296, 200, 20));
        NSButton *ok = button(c, @"OK", NSBezelStyleRounded, NSMakeRect(20, 260, 100, 32));
        ok.keyEquivalent = @"\r";                       /* default button */
        button(c, @"Cancel", NSBezelStyleRounded, NSMakeRect(130, 260, 100, 32));
        NSButton *dis = button(c, @"Disabled", NSBezelStyleRounded, NSMakeRect(240, 260, 100, 32));
        dis.enabled = NO;
        button(c, @"Wide push button", NSBezelStyleRounded, NSMakeRect(20, 222, 320, 32));

        label(c, @"Other bezel styles", NSMakeRect(20, 186, 200, 20));
        button(c, @"Square", NSBezelStyleRegularSquare, NSMakeRect(20, 140, 100, 40));
        button(c, @"Shadowless", NSBezelStyleShadowlessSquare, NSMakeRect(130, 140, 100, 40));
        button(c, @"Small sq.", NSBezelStyleSmallSquare, NSMakeRect(240, 140, 100, 40));
        button(c, @"Textured", NSBezelStyleTexturedRounded, NSMakeRect(20, 96, 100, 28));
        button(c, @"Round rect", NSBezelStyleRoundRect, NSMakeRect(130, 96, 100, 24));
        button(c, @"Recessed", NSBezelStyleRecessed, NSMakeRect(240, 96, 100, 24));
        button(c, @"Inline", NSBezelStyleInline, NSMakeRect(350, 98, 80, 20));
        button(c, @"", NSBezelStyleHelpButton, NSMakeRect(20, 40, 25, 25));
        button(c, @"", NSBezelStyleCircular, NSMakeRect(60, 36, 32, 32));
        button(c, @"Small", NSBezelStyleRounded, NSMakeRect(110, 40, 80, 28));

        [w makeKeyAndOrderFront:nil];
        printf("window shown\n"); fflush(stdout);
        [NSApp run];
    }
    return 0;
}
