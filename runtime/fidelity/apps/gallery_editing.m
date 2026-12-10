/* fidelity gallery 9: a focused text field while editing long text (the caret is at the end) and
 * a second field with short text - shows where the field editor scrolls to.
 * SPDX-License-Identifier: MIT OR Apache-2.0 */
#import "fidelity_compat.h"

@interface NSObject (EditingDecls)
- (void)insertText:(id)s;
@end
@interface NSControl (EditingDecls)
- (id)currentEditor;
@end

@interface Filler : NSObject
@property (strong) NSWindow *w;
@property (strong) NSTextField *f;
@end
@implementation Filler
- (void)fill:(id)x {
    [self.w makeFirstResponder:self.f];
    [[self.f currentEditor] insertText:@"The quick brown fox jumps over the lazy dog, then keeps running across the field until the end of the line and beyond it"];
}
@end

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        NSWindow *w = [[NSWindow alloc] initWithContentRect:NSMakeRect(120, 120, 420, 120)
                                                  styleMask:(NSWindowStyleMaskTitled | NSWindowStyleMaskClosable)
                                                    backing:NSBackingStoreBuffered defer:NO];
        w.title = @"Editing";
        NSTextField *a = [[NSTextField alloc] initWithFrame:NSMakeRect(20, 70, 380, 24)];
        [[w contentView] addSubview:a];
        NSTextField *b = [[NSTextField alloc] initWithFrame:NSMakeRect(20, 30, 380, 24)];
        b.stringValue = @"Short text";
        [[w contentView] addSubview:b];
        Filler *fl = [Filler new];
        fl.w = w; fl.f = a;
        [w makeKeyAndOrderFront:nil];
        [fl performSelector:@selector(fill:) withObject:nil afterDelay:0.3];
        printf("window shown\n"); fflush(stdout);
        [NSApp run];
    }
    return 0;
}
