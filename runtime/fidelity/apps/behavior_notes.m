/* behavior_notes.m - regression app for two Darling AppKit input bugs (see theme/MacboxTheme.m,
 * "behaviour fixes"): editing restart after -setStringValue: during editing, and click counting.
 * SPDX-License-Identifier: MIT OR Apache-2.0
 *
 * A notes-style window: a text field, an "Add" button whose action appends the field's text and
 * clears the field with [field setStringValue:@""] (exactly what examples/darling-notes does), and a
 * log of every mouse-down's clickCount on the field and the button.
 *
 * Modes
 *   default             wait for real input (driven by xdotool on Linux, see linux/behavior-e2e.sh)
 *   BEHAVIOR_SELFTEST=1 drive itself with synthetic NSEvents through -[NSWindow sendEvent:] and
 *                       NSApp's queue, 3 cycles of: click field, type "n<i>", click Add; then print
 *                       RESULT and exit. Same source and same script on macOS and on Darling.
 * Output lines: "CLICK <field|button> count=<n>", "ADD <text>", "RESULT notes=<n> ...".
 */
#import "fidelity_compat.h"
#include <stdio.h>
#include <stdlib.h>

@interface NSEvent (BehaviorDecls)
+ (NSEvent *)mouseEventWithType:(NSUInteger)type location:(NSPoint)location modifierFlags:(NSUInteger)flags
                      timestamp:(NSTimeInterval)time windowNumber:(NSInteger)wn context:(id)context
                    eventNumber:(NSInteger)en clickCount:(NSInteger)cc pressure:(float)pressure;
+ (NSEvent *)keyEventWithType:(NSUInteger)type location:(NSPoint)location modifierFlags:(NSUInteger)flags
                    timestamp:(NSTimeInterval)time windowNumber:(NSInteger)wn context:(id)context
                   characters:(NSString *)keys charactersIgnoringModifiers:(NSString *)ukeys
                    isARepeat:(BOOL)rep keyCode:(unsigned short)code;
- (NSInteger)clickCount;
@end
@interface NSApplication (BehaviorDecls)
- (void)postEvent:(NSEvent *)event atStart:(BOOL)flag;
@end
@interface NSControl (BehaviorDecls)
- (id)currentEditor;
@end
@interface NSView (BehaviorDecls)
- (NSRect)convertRect:(NSRect)r toView:(NSView *)v;
@end

@interface LogField : NSTextField
@end
@implementation LogField
- (void)mouseDown:(NSEvent *)e { printf("CLICK field count=%ld\n", (long)[e clickCount]); fflush(stdout); [super mouseDown:e]; }
@end
@interface LogButton : NSButton
@end
@implementation LogButton
- (void)mouseDown:(NSEvent *)e { printf("CLICK button count=%ld\n", (long)[e clickCount]); fflush(stdout); [super mouseDown:e]; }
@end

@interface Ctl : NSObject
@property (strong) NSWindow *w;
@property (strong) NSTextField *field;
@property (strong) NSButton *add;
@property (strong) NSMutableArray *notes;
@property int step;
@end

@implementation Ctl
- (void)add:(id)sender {
    NSString *t = [self.field stringValue];
    if ([t length] == 0) { printf("ADD (empty)\n"); fflush(stdout); return; }
    [self.notes addObject:t];
    printf("ADD %s\n", [t UTF8String]); fflush(stdout);
    [self.field setStringValue:@""];
}
- (NSPoint)centerOf:(NSView *)v {
    NSRect r = [v convertRect:[v bounds] toView:nil];
    return NSMakePoint(r.origin.x + r.size.width / 2, r.origin.y + r.size.height / 2);
}
- (void)clickAt:(NSView *)v {
    NSPoint p = [self centerOf:v];
    NSInteger wn = [self.w windowNumber];
    NSEvent *down = [NSEvent mouseEventWithType:1 location:p modifierFlags:0 timestamp:0 windowNumber:wn context:nil eventNumber:0 clickCount:1 pressure:1];
    NSEvent *up = [NSEvent mouseEventWithType:2 location:p modifierFlags:0 timestamp:0 windowNumber:wn context:nil eventNumber:0 clickCount:1 pressure:0];
    [NSApp postEvent:up atStart:NO];   /* consumed by the control's tracking loop */
    [self.w sendEvent:down];
}
- (void)type:(NSString *)s {
    for (NSUInteger i = 0; i < [s length]; i++) {
        NSString *c = [s substringWithRange:NSMakeRange(i, 1)];
        NSEvent *k = [NSEvent keyEventWithType:10 location:NSZeroPoint modifierFlags:0 timestamp:0 windowNumber:[self.w windowNumber]
                                       context:nil characters:c charactersIgnoringModifiers:c isARepeat:NO keyCode:0];
        [self.w sendEvent:k];
    }
}
- (void)tick:(NSTimer *)t {
    int cycle = self.step / 3, phase = self.step % 3;
    if (cycle == 3) {
        BOOL fr = [self.w firstResponder] == self.field || [self.field currentEditor] != nil;
        printf("RESULT notes=%lu expected=3 field_text=\"%s\" field_editing=%d\n", (unsigned long)[self.notes count],
               [[self.field stringValue] UTF8String], fr);
        fflush(stdout);
        exit([self.notes count] == 3 ? 0 : 1);
    }
    if (phase == 0) [self clickAt:self.field];
    else if (phase == 1) [self type:[NSString stringWithFormat:@"n%d", cycle + 1]];
    else [self clickAt:self.add];
    self.step++;
}
@end

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        Ctl *c = [Ctl new];
        c.notes = [NSMutableArray array];
        c.w = [[NSWindow alloc] initWithContentRect:NSMakeRect(100, 100, 420, 120)
                                          styleMask:(NSWindowStyleMaskTitled | NSWindowStyleMaskClosable)
                                            backing:NSBackingStoreBuffered defer:NO];
        c.w.title = @"Behavior";
        c.field = [[LogField alloc] initWithFrame:NSMakeRect(20, 60, 280, 24)];
        [[c.w contentView] addSubview:c.field];
        c.add = [[LogButton alloc] initWithFrame:NSMakeRect(310, 56, 90, 32)];
        c.add.title = @"Add";
        c.add.bezelStyle = NSBezelStyleRounded;
        c.add.target = c; c.add.action = @selector(add:);
        [[c.w contentView] addSubview:c.add];
        [c.w makeKeyAndOrderFront:nil];
        printf("window shown\n"); fflush(stdout);
        if (getenv("BEHAVIOR_SELFTEST")) {
            [NSApp activateIgnoringOtherApps:YES];
            [NSTimer scheduledTimerWithTimeInterval:0.25 target:c selector:@selector(tick:) userInfo:nil repeats:YES];
        }
        [NSApp run];
    }
    return 0;
}
