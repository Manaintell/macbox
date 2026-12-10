/* macbox darwin-bins test: AppKit window + button + label under Darling/X11.
 * Build: mac-cc -fobjc-arc -framework AppKit -o appkit_window appkit_window.m
 * Needs an X server (DISPLAY), e.g. Xvfb. Holds the window open for
 * $MACBOX_HOLD_SECONDS (default 2) so a harness can screenshot it, then quits.
 * SPDX-License-Identifier: MIT OR Apache-2.0 */
#import <AppKit/AppKit.h>
#import <pthread.h>
#import <unistd.h>

static void *watchdog(void *arg) {
    sleep(60);
    printf("watchdog: app did not terminate\n");
    fflush(stdout);
    _exit(5);
}

@interface AppDelegate : NSObject <NSApplicationDelegate>
@property (strong) NSWindow *window;
@property (strong) NSTextField *label;
- (void)clicked:(id)sender;
- (void)quit:(NSTimer *)t;
@end

@implementation AppDelegate
- (void)applicationDidFinishLaunching:(NSNotification *)note {
    printf("did finish launching\n");

    NSMenu *bar = [[NSMenu alloc] initWithTitle:@"Main"];
    NSMenuItem *appItem = [[NSMenuItem alloc] initWithTitle:@"App" action:NULL keyEquivalent:@""];
    [bar addItem:appItem];
    NSMenu *appMenu = [[NSMenu alloc] initWithTitle:@"App"];
    [appMenu addItemWithTitle:@"Quit" action:@selector(terminate:) keyEquivalent:@"q"];
    [appItem setSubmenu:appMenu];
    [NSApp setMainMenu:bar];

    self.window = [[NSWindow alloc] initWithContentRect:NSMakeRect(100, 100, 420, 260)
                                              styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskResizable
                                                backing:NSBackingStoreBuffered
                                                  defer:NO];
    self.window.title = @"macbox AppKit test";
    self.window.releasedWhenClosed = NO;
    self.window.backgroundColor = [NSColor colorWithCalibratedRed:0.92 green:0.94 blue:0.98 alpha:1.0];

    self.label = [[NSTextField alloc] initWithFrame:NSMakeRect(40, 180, 340, 28)];
    self.label.stringValue = @"Hello from AppKit on Linux";
    self.label.editable = NO;
    self.label.bezeled = NO;
    self.label.drawsBackground = NO;
    self.label.font = [NSFont systemFontOfSize:18];
    [self.window.contentView addSubview:self.label];

    NSButton *button = [[NSButton alloc] initWithFrame:NSMakeRect(140, 90, 140, 36)];
    button.title = @"Click me";
    [button setButtonType:NSButtonTypeMomentaryPushIn];
    button.bezelStyle = NSBezelStyleRounded;
    button.target = self;
    button.action = @selector(clicked:);
    [self.window.contentView addSubview:button];

    [self.window makeKeyAndOrderFront:nil];
    printf("window shown\n");
    printf("visible=%d subviews=%lu title=%s\n", self.window.isVisible,
           (unsigned long)[self.window.contentView subviews].count, [self.window.title UTF8String]);
    NSRect f = [NSScreen mainScreen].frame;
    printf("screen ok=%d\n", f.size.width > 0 && f.size.height > 0);
    fflush(stdout);

    [button performClick:nil];   /* programmatic click -> target/action */

    const char *hold = getenv("MACBOX_HOLD_SECONDS");
    double secs = hold ? atof(hold) : 2.0;
    [NSTimer scheduledTimerWithTimeInterval:secs target:self selector:@selector(quit:) userInfo:nil repeats:NO];
}
- (void)clicked:(id)sender {
    self.label.stringValue = @"Button clicked";
    printf("button clicked: label=%s\n", [self.label.stringValue UTF8String]);
    fflush(stdout);
}
- (void)quit:(NSTimer *)t {
    printf("quitting\n");
    fflush(stdout);
    [NSApp terminate:nil];
}
- (void)applicationWillTerminate:(NSNotification *)note {
    printf("will terminate\n");
    fflush(stdout);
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
    printf("run returned\n");
    return 0;
}
