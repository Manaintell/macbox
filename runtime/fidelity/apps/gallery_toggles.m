/* fidelity gallery 3: checkboxes, radio buttons, pop-up button, sliders, progress bar.
 * SPDX-License-Identifier: MIT OR Apache-2.0 */
#import "fidelity_compat.h"

static NSButton *toggle(NSView *parent, NSString *title, NSButtonType type, NSInteger state, NSRect f) {
    NSButton *b = [[NSButton alloc] initWithFrame:f];
    [b setButtonType:type];
    b.title = title;
    if (state < 0) { b.allowsMixedState = YES; }
    b.state = state;
    [parent addSubview:b];
    return b;
}

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        NSWindow *w = [[NSWindow alloc] initWithContentRect:NSMakeRect(120, 120, 480, 340)
                                                  styleMask:(NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskMiniaturizable)
                                                    backing:NSBackingStoreBuffered defer:NO];
        w.title = @"Toggles";
        NSView *c = [w contentView];

        toggle(c, @"Checkbox on", NSButtonTypeSwitch, NSControlStateValueOn, NSMakeRect(20, 296, 200, 20));
        toggle(c, @"Checkbox off", NSButtonTypeSwitch, NSControlStateValueOff, NSMakeRect(20, 270, 200, 20));
        toggle(c, @"Checkbox mixed", NSButtonTypeSwitch, NSControlStateValueMixed, NSMakeRect(20, 244, 200, 20));
        NSButton *dis = toggle(c, @"Checkbox disabled", NSButtonTypeSwitch, NSControlStateValueOn, NSMakeRect(20, 218, 200, 20));
        dis.enabled = NO;

        toggle(c, @"Radio selected", NSButtonTypeRadio, NSControlStateValueOn, NSMakeRect(250, 296, 200, 20));
        toggle(c, @"Radio unselected", NSButtonTypeRadio, NSControlStateValueOff, NSMakeRect(250, 270, 200, 20));
        NSButton *rd = toggle(c, @"Radio disabled", NSButtonTypeRadio, NSControlStateValueOff, NSMakeRect(250, 244, 200, 20));
        rd.enabled = NO;

        NSPopUpButton *pop = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(18, 166, 180, 26) pullsDown:NO];
        [pop addItemsWithTitles:@[ @"Pop-up item", @"Second", @"Third" ]];
        [pop selectItemAtIndex:0];
        [c addSubview:pop];

        NSPopUpButton *pull = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(248, 166, 180, 26) pullsDown:YES];
        [pull addItemsWithTitles:@[ @"Pull-down", @"One", @"Two" ]];
        [c addSubview:pull];

        NSSlider *s = [[NSSlider alloc] initWithFrame:NSMakeRect(20, 116, 200, 24)];
        s.minValue = 0; s.maxValue = 100; s.doubleValue = 30;
        [c addSubview:s];

        NSSlider *t = [[NSSlider alloc] initWithFrame:NSMakeRect(250, 108, 200, 32)];
        t.minValue = 0; t.maxValue = 100; t.doubleValue = 70; t.numberOfTickMarks = 11;
        [c addSubview:t];

        NSProgressIndicator *pi = [[NSProgressIndicator alloc] initWithFrame:NSMakeRect(20, 60, 430, 20)];
        pi.indeterminate = NO; pi.minValue = 0; pi.maxValue = 100; pi.doubleValue = 60;
        [c addSubview:pi];

        [w makeKeyAndOrderFront:nil];
        printf("window shown\n"); fflush(stdout);
        [NSApp run];
    }
    return 0;
}
