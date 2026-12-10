/* fidelity gallery 2: text fields (bezeled, square, disabled, secure, placeholder) and the focus ring.
 * SPDX-License-Identifier: MIT OR Apache-2.0 */
#import "fidelity_compat.h"

static NSTextField *field(NSView *parent, NSRect f, NSString *text) {
    NSTextField *t = [[NSTextField alloc] initWithFrame:f];
    t.stringValue = text;
    [parent addSubview:t];
    return t;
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
        NSWindow *w = [[NSWindow alloc] initWithContentRect:NSMakeRect(120, 120, 480, 320)
                                                  styleMask:(NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable)
                                                    backing:NSBackingStoreBuffered defer:NO];
        w.title = @"Text Fields";
        NSView *c = [w contentView];

        label(c, @"Name:", NSMakeRect(20, 272, 100, 20));
        NSTextField *focused = field(c, NSMakeRect(130, 270, 320, 24), @"");
        focused.placeholderString = @"Placeholder text";

        label(c, @"City:", NSMakeRect(20, 232, 100, 20));
        field(c, NSMakeRect(130, 230, 320, 24), @"Cupertino");

        label(c, @"Disabled:", NSMakeRect(20, 192, 100, 20));
        NSTextField *d = field(c, NSMakeRect(130, 190, 320, 24), @"Not editable");
        d.enabled = NO;

        label(c, @"Password:", NSMakeRect(20, 152, 100, 20));
        NSSecureTextField *p = [[NSSecureTextField alloc] initWithFrame:NSMakeRect(130, 150, 320, 24)];
        p.stringValue = @"secret";
        [c addSubview:p];

        label(c, @"Bordered:", NSMakeRect(20, 112, 100, 20));
        NSTextField *sq = field(c, NSMakeRect(130, 110, 320, 24), @"Square border");
        sq.bezeled = NO; sq.bordered = YES;

        label(c, @"Large:", NSMakeRect(20, 64, 100, 20));
        NSTextField *big = field(c, NSMakeRect(130, 56, 320, 32), @"Large 17 pt text");
        big.font = [NSFont systemFontOfSize:17];

        [w makeKeyAndOrderFront:nil];
        [w makeFirstResponder:focused];
        printf("window shown\n"); fflush(stdout);
        [NSApp run];
    }
    return 0;
}
