/* fidelity gallery 8: an NSAlert run app-modally (warning style, message, informative text and
 * two buttons). Capture with FIDELITY_PICK=any (the alert panel is the only window).
 * SPDX-License-Identifier: MIT OR Apache-2.0 */
#import "fidelity_compat.h"

@interface Shower : NSObject
- (void)show:(id)x;
@end
@implementation Shower
- (void)show:(id)x {
    NSAlert *a = [NSAlert new];
    a.messageText = @"Delete “Project plan.md”?";
    a.informativeText = @"This item will be deleted immediately. You can’t undo this action.";
    [a addButtonWithTitle:@"Delete"];
    [a addButtonWithTitle:@"Cancel"];
    printf("window shown\n"); fflush(stdout);
    [a runModal];
}
@end

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        Shower *s = [Shower new];
        [s performSelector:@selector(show:) withObject:nil afterDelay:0.2];
        [NSApp run];
    }
    return 0;
}
