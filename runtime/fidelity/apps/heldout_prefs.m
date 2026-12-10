/* HELD-OUT app 1 (never used for tuning the theme): a settings window mixing controls in a
 * typical layout - section labels, pop-up, checkboxes, radio group, slider, text field and a
 * Cancel / Save button pair. Scored separately from the tuned galleries.
 * SPDX-License-Identifier: MIT OR Apache-2.0 */
#import "fidelity_compat.h"

static NSTextField *label(NSView *p, NSString *s, NSRect f, BOOL bold) {
    NSTextField *l = [[NSTextField alloc] initWithFrame:f];
    l.stringValue = s; l.editable = NO; l.selectable = NO; l.bezeled = NO; l.bordered = NO; l.drawsBackground = NO;
    l.font = bold ? [NSFont boldSystemFontOfSize:13] : [NSFont systemFontOfSize:13];
    l.alignment = NSTextAlignmentRight;
    [p addSubview:l];
    return l;
}
static NSButton *check(NSView *p, NSString *t, NSButtonType type, BOOL on, NSRect f) {
    NSButton *b = [[NSButton alloc] initWithFrame:f];
    [b setButtonType:type]; b.title = t; b.state = on ? NSControlStateValueOn : NSControlStateValueOff;
    [p addSubview:b];
    return b;
}

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        NSWindow *w = [[NSWindow alloc] initWithContentRect:NSMakeRect(140, 140, 500, 360)
                                                  styleMask:(NSWindowStyleMaskTitled | NSWindowStyleMaskClosable)
                                                    backing:NSBackingStoreBuffered defer:NO];
        w.title = @"Settings";
        NSView *c = [w contentView];
        label(c, @"Default browser:", NSMakeRect(20, 312, 150, 20), NO);
        NSPopUpButton *pop = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(178, 308, 200, 26) pullsDown:NO];
        [pop addItemsWithTitles:@[ @"Safari", @"Firefox", @"Chromium" ]];
        [c addSubview:pop];
        label(c, @"Startup:", NSMakeRect(20, 272, 150, 20), NO);
        check(c, @"Open last session", NSButtonTypeSwitch, YES, NSMakeRect(180, 272, 260, 20));
        check(c, @"Check for updates automatically", NSButtonTypeSwitch, NO, NSMakeRect(180, 248, 280, 20));
        label(c, @"Theme:", NSMakeRect(20, 208, 150, 20), NO);
        check(c, @"Light", NSButtonTypeRadio, NO, NSMakeRect(180, 208, 100, 20));
        check(c, @"Dark", NSButtonTypeRadio, NO, NSMakeRect(180, 184, 100, 20));
        check(c, @"Automatic", NSButtonTypeRadio, YES, NSMakeRect(180, 160, 120, 20));
        label(c, @"Text size:", NSMakeRect(20, 120, 150, 20), NO);
        NSSlider *s = [[NSSlider alloc] initWithFrame:NSMakeRect(180, 118, 220, 24)];
        s.minValue = 0; s.maxValue = 10; s.doubleValue = 4;
        [c addSubview:s];
        label(c, @"Home page:", NSMakeRect(20, 82, 150, 20), NO);
        NSTextField *home = [[NSTextField alloc] initWithFrame:NSMakeRect(180, 80, 290, 24)];
        home.stringValue = @"https://example.org/start";
        [c addSubview:home];
        NSButton *cancel = [[NSButton alloc] initWithFrame:NSMakeRect(290, 16, 90, 32)];
        cancel.title = @"Cancel"; cancel.bezelStyle = NSBezelStyleRounded;
        [c addSubview:cancel];
        NSButton *save = [[NSButton alloc] initWithFrame:NSMakeRect(390, 16, 90, 32)];
        save.title = @"Save"; save.bezelStyle = NSBezelStyleRounded; save.keyEquivalent = @"\r";
        [c addSubview:save];
        [w makeKeyAndOrderFront:nil];
        [w makeFirstResponder:w];
        printf("window shown\n"); fflush(stdout);
        [NSApp run];
    }
    return 0;
}
