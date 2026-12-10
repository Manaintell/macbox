/* macbox darwin-bins sample app: a modern-style AppKit window built in code with
 * NSViewController, NSStackView and Auto Layout anchors.
 * Prints the resolved frames (so the layout is checked exactly), prints READY
 * once the window is up, holds it for $MACBOX_HOLD_SECONDS (default 2) for a
 * screenshot, then quits.
 * Build: mac-cc -fobjc-arc -framework AppKit -o appkit_layout appkit_layout.m
 * SPDX-License-Identifier: MIT OR Apache-2.0 */
#import <Cocoa/Cocoa.h>
#import <pthread.h>
#import <unistd.h>

static void *watchdog(void *arg) {
    sleep(60);
    printf("watchdog: app did not terminate\n");
    fflush(stdout);
    _exit(5);
}

static void frame(const char *name, NSView *v) {
    NSRect f = v.frame;
    printf("%-9s x=%g y=%g w=%g h=%g\n", name, f.origin.x, f.origin.y, f.size.width, f.size.height);
}

/* A coloured box with no intrinsic size: Auto Layout must size it. */
@interface Swatch : NSView
@property (strong) NSColor *color;
@end
@implementation Swatch
- (void)drawRect:(NSRect)dirty {
    [self.color setFill];
    NSRectFill(self.bounds);
}
@end

@interface FormController : NSViewController
@property (strong) NSStackView *stack;
@property (strong) NSTextField *heading;
@property (strong) NSTextField *status;
@property (strong) Swatch *banner;
@property (strong) Swatch *badge;
@property (strong) NSButton *ok;
@property (strong) NSButton *cancel;
@property BOOL didLoad;
@end

@implementation FormController
- (void)loadView {
    self.view = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 480, 320)];
}
- (void)viewDidLoad {
    [super viewDidLoad];
    self.didLoad = YES;
    NSView *root = self.view;

    self.banner = [Swatch new];
    self.banner.color = [NSColor systemBlueColor];
    self.banner.translatesAutoresizingMaskIntoConstraints = NO;
    [root addSubview:self.banner];

    self.heading = [NSTextField labelWithString:@"Account settings"];
    self.heading.font = [NSFont systemFontOfSize:20 weight:NSFontWeightBold];
    NSTextField *nameLabel = [NSTextField labelWithString:@"Name:"];
    NSTextField *name = [NSTextField textFieldWithString:@"Ada Lovelace"];
    [name.widthAnchor constraintEqualToConstant:220].active = YES;
    NSStackView *row = [NSStackView stackViewWithViews:@[nameLabel, name]];
    row.orientation = NSUserInterfaceLayoutOrientationHorizontal;
    row.spacing = 12;
    NSButton *check = [NSButton checkboxWithTitle:@"Send me updates" target:nil action:NULL];
    self.status = [NSTextField labelWithString:@"Not saved yet"];
    self.status.textColor = [NSColor secondaryLabelColor];

    self.ok = [NSButton buttonWithTitle:@"Save" target:self action:@selector(save:)];
    self.cancel = [NSButton buttonWithTitle:@"Cancel" target:nil action:NULL];
    NSStackView *buttons = [NSStackView stackViewWithViews:@[self.cancel, self.ok]];
    buttons.spacing = 8;

    self.stack = [NSStackView stackViewWithViews:@[self.heading, row, check, self.status, buttons]];
    self.stack.orientation = NSUserInterfaceLayoutOrientationVertical;
    self.stack.alignment = NSLayoutAttributeLeading;
    self.stack.spacing = 10;
    self.stack.translatesAutoresizingMaskIntoConstraints = NO;
    [root addSubview:self.stack];

    self.badge = [Swatch new];
    self.badge.color = [NSColor systemOrangeColor];
    self.badge.translatesAutoresizingMaskIntoConstraints = NO;
    [root addSubview:self.badge];

    [NSLayoutConstraint activateConstraints:@[
        [self.banner.topAnchor constraintEqualToAnchor:root.topAnchor],
        [self.banner.leadingAnchor constraintEqualToAnchor:root.leadingAnchor],
        [self.banner.trailingAnchor constraintEqualToAnchor:root.trailingAnchor],
        [self.banner.heightAnchor constraintEqualToConstant:40],

        [self.stack.topAnchor constraintEqualToAnchor:self.banner.bottomAnchor constant:20],
        [self.stack.leadingAnchor constraintEqualToAnchor:root.leadingAnchor constant:24],
        [self.stack.trailingAnchor constraintLessThanOrEqualToAnchor:root.trailingAnchor constant:-24],

        [self.badge.widthAnchor constraintEqualToConstant:48],
        [self.badge.heightAnchor constraintEqualToAnchor:self.badge.widthAnchor multiplier:0.5],
        [self.badge.trailingAnchor constraintEqualToAnchor:root.trailingAnchor constant:-16],
        [self.badge.bottomAnchor constraintEqualToAnchor:root.bottomAnchor constant:-16],
    ]];
    NSLayoutConstraint *c = [NSLayoutConstraint constraintWithItem:self.badge attribute:NSLayoutAttributeTop
                                                         relatedBy:NSLayoutRelationEqual toItem:nil
                                                         attribute:NSLayoutAttributeNotAnAttribute multiplier:1 constant:0];
    printf("constraint api: first=%d attr=%ld active=%d\n", c.firstItem == self.badge, (long)c.firstAttribute, c.active);
}
- (void)save:(id)sender {
    self.status.stringValue = @"Saved";
    printf("save clicked: status=%s\n", self.status.stringValue.UTF8String);
}
@end

@interface AppDelegate : NSObject <NSApplicationDelegate>
@property (strong) NSWindow *window;
@property (strong) FormController *form;
@end

@implementation AppDelegate
- (void)applicationDidFinishLaunching:(NSNotification *)note {
    self.form = [FormController new];
    self.window = [NSWindow windowWithContentViewController:self.form];
    self.window.title = @"macbox layout";
    [self.window setFrameTopLeftPoint:NSMakePoint(40, 720)];
    printf("viewDidLoad called=%d window content is vc view=%d\n", self.form.didLoad,
           self.window.contentView == self.form.view);
    [self.window makeKeyAndOrderFront:nil];
    [self.window layoutIfNeeded];

    NSView *root = self.form.view;
    frame("root", root);
    frame("banner", self.form.banner);
    frame("stack", self.form.stack);
    frame("badge", self.form.badge);
    NSRect ok = [root convertRect:self.form.ok.bounds fromView:self.form.ok];
    NSRect cancel = [root convertRect:self.form.cancel.bounds fromView:self.form.cancel];
    NSRect title = [root convertRect:self.form.heading.bounds fromView:self.form.heading];
    NSRect stack = self.form.stack.frame;
    printf("checks: banner-full-width=%d banner-at-top=%d stack-below-banner=%d stack-left=%g\n",
           NSWidth(self.form.banner.frame) == NSWidth(root.bounds), NSMaxY(self.form.banner.frame) == NSHeight(root.bounds),
           NSMaxY(stack) == NSMinY(self.form.banner.frame) - 20, NSMinX(stack));
    printf("checks: title-top-left=%d buttons-in-row=%d save-right-of-cancel=%d badge-corner=%d\n",
           NSMinX(title) == 24 && NSMaxY(title) == NSMaxY(stack), NSMinY(ok) == NSMinY(cancel),
           NSMinX(ok) >= NSMaxX(cancel) + 8, NSMaxX(self.form.badge.frame) == NSWidth(root.bounds) - 16 && NSMinY(self.form.badge.frame) == 16);
    printf("checks: arranged=%lu nonzero-labels=%d\n", (unsigned long)self.form.stack.arrangedSubviews.count,
           NSWidth(title) > 0 && NSHeight(title) > 0);

    /* Resize the window: the pinned views follow. */
    [self.window setContentSize:NSMakeSize(560, 360)];
    [self.window layoutIfNeeded];
    printf("after resize: root w=%g banner w=%g badge x=%g\n", NSWidth(root.bounds), NSWidth(self.form.banner.frame),
           NSMinX(self.form.badge.frame));
    [self.form.ok performClick:nil];
    /* Back to the original size for the screenshot: Darling's X11 window does not
     * repaint the area it gains when the content size grows after it is shown. */
    [self.window setContentSize:NSMakeSize(480, 320)];
    [self.window layoutIfNeeded];
    [self.window display];
    printf("restored: root w=%g badge x=%g\n", NSWidth(root.bounds), NSMinX(self.form.badge.frame));

    printf("READY\n");
    fflush(stdout);
    const char *hold = getenv("MACBOX_HOLD_SECONDS");
    [NSTimer scheduledTimerWithTimeInterval:hold ? atof(hold) : 2.0 repeats:NO block:^(NSTimer *t) {
        printf("quitting\n");
        fflush(stdout);
        [NSApp terminate:nil];
    }];
}
@end

int main(int argc, const char **argv) {
    pthread_t wd;
    pthread_create(&wd, NULL, watchdog, NULL);
    @autoreleasepool {
        NSApplication *app = [NSApplication sharedApplication];
        [app setActivationPolicy:NSApplicationActivationPolicyRegular];
        AppDelegate *delegate = [AppDelegate new];
        app.delegate = delegate;
        [app run];
    }
    return 0;
}
