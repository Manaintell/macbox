/* macbox darwin-bins sample app: the controls, menus and drawing a typical
 * small macOS utility uses -- main menu with submenus and key equivalents,
 * convenience-constructed labels/buttons/checkboxes/radios/text fields, slider,
 * progress bar, pop-up button, box, an NSImage drawn in code shown in an
 * NSImageView, a custom view drawing with NSBezierPath/system colours/
 * attributed text, an NSAlert run modally (and dismissed by a timer), timers.
 * Prints READY once the window is up, holds it for $MACBOX_HOLD_SECONDS
 * (default 2) for a screenshot, then quits.
 * Build: mac-cc -fobjc-arc -framework Cocoa -o appkit_controls appkit_controls.m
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

/* A small chart drawn with NSBezierPath, system colours and attributed strings. */
@interface ChartView : NSView
@property (copy) NSArray<NSNumber *> *values;
@end
@implementation ChartView
- (BOOL)isFlipped { return NO; }
- (void)drawRect:(NSRect)dirty {
    [[NSColor whiteColor] setFill];
    NSRectFill(self.bounds);
    [[NSColor separatorColor] setStroke];
    [NSBezierPath strokeRect:NSInsetRect(self.bounds, 0.5, 0.5)];
    NSArray<NSColor *> *colors = @[[NSColor systemRedColor], [NSColor systemGreenColor], [NSColor systemBlueColor],
                                   [NSColor systemOrangeColor], [NSColor systemPurpleColor]];
    CGFloat w = (NSWidth(self.bounds) - 20) / self.values.count;
    [self.values enumerateObjectsUsingBlock:^(NSNumber *v, NSUInteger i, BOOL *stop) {
        NSRect bar = NSMakeRect(10 + i * w + 4, 24, w - 8, v.doubleValue * (NSHeight(self.bounds) - 34));
        [colors[i % colors.count] setFill];
        [[NSBezierPath bezierPathWithRoundedRect:bar xRadius:3 yRadius:3] fill];
    }];
    NSBezierPath *line = [NSBezierPath bezierPath];
    [line moveToPoint:NSMakePoint(10, 20)];
    [line lineToPoint:NSMakePoint(NSWidth(self.bounds) - 10, 20)];
    line.lineWidth = 2;
    [[NSColor darkGrayColor] setStroke];
    [line stroke];
    NSDictionary *attrs = @{NSFontAttributeName: [NSFont systemFontOfSize:11 weight:NSFontWeightMedium],
                            NSForegroundColorAttributeName: [NSColor secondaryLabelColor]};
    [@"Weekly totals" drawAtPoint:NSMakePoint(12, 4) withAttributes:attrs];
}
@end

static NSMenu *recentItem(NSMenu *file) { return [file itemWithTitle:@"Open Recent"].submenu; }

@interface AppDelegate : NSObject <NSApplicationDelegate>
@property (strong) NSWindow *window;
@property (strong) NSTextField *status;
@property (strong) NSSlider *slider;
@property (strong) NSProgressIndicator *progress;
@property (strong) NSButton *check;
@property (strong) NSPopUpButton *popup;
@property (strong) NSTextField *entry;
@property int ticks;
@end

@implementation AppDelegate
- (NSMenu *)buildMenu {
    NSMenu *bar = [[NSMenu alloc] initWithTitle:@"Main"];
    NSMenuItem *appItem = [bar addItemWithTitle:@"App" action:NULL keyEquivalent:@""];
    NSMenu *appMenu = [[NSMenu alloc] initWithTitle:@"App"];
    [appMenu addItemWithTitle:@"About macbox" action:@selector(orderFrontStandardAboutPanel:) keyEquivalent:@""];
    [appMenu addItem:[NSMenuItem separatorItem]];
    [appMenu addItemWithTitle:@"Quit" action:@selector(terminate:) keyEquivalent:@"q"];
    appItem.submenu = appMenu;

    NSMenuItem *fileItem = [bar addItemWithTitle:@"File" action:NULL keyEquivalent:@""];
    NSMenu *fileMenu = [[NSMenu alloc] initWithTitle:@"File"];
    NSMenuItem *save = [fileMenu addItemWithTitle:@"Save As..." action:@selector(save:) keyEquivalent:@"s"];
    save.keyEquivalentModifierMask = NSEventModifierFlagCommand | NSEventModifierFlagShift;
    save.target = self;
    NSMenuItem *recent = [fileMenu addItemWithTitle:@"Open Recent" action:NULL keyEquivalent:@""];
    NSMenu *recentMenu = [[NSMenu alloc] initWithTitle:@"Open Recent"];
    for (NSString *name in @[@"notes.txt", @"todo.md"]) {
        NSMenuItem *it = [recentMenu addItemWithTitle:name action:@selector(openRecent:) keyEquivalent:@""];
        it.target = self;
        it.representedObject = name;
    }
    [fileMenu setSubmenu:recentMenu forItem:recent];
    fileItem.submenu = fileMenu;
    return bar;
}

- (void)applicationDidFinishLaunching:(NSNotification *)note {
    NSApp.mainMenu = [self buildMenu];
    NSMenu *file = [NSApp.mainMenu itemWithTitle:@"File"].submenu;
    NSMenuItem *saveItem = [file itemAtIndex:0];
    printf("menu: top=%ld file=%ld recent=%ld save-key=%s shift=%d\n", (long)NSApp.mainMenu.numberOfItems,
           (long)file.numberOfItems, (long)[file itemWithTitle:@"Open Recent"].submenu.numberOfItems,
           saveItem.keyEquivalent.UTF8String, (saveItem.keyEquivalentModifierMask & NSEventModifierFlagShift) != 0);

    self.window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 560, 380)
                                              styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable |
                                                        NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable
                                                backing:NSBackingStoreBuffered defer:NO];
    self.window.title = @"macbox controls";
    [self.window setFrameTopLeftPoint:NSMakePoint(40, 720)];
    NSView *root = self.window.contentView;

    NSTextField *heading = [NSTextField labelWithString:@"Controls gallery"];
    heading.font = [NSFont boldSystemFontOfSize:18];
    [heading sizeToFit];   /* the constructor sized it for the default font */
    [heading setFrameOrigin:NSMakePoint(20, 330)];
    [root addSubview:heading];

    self.entry = [NSTextField textFieldWithString:@"hello"];
    self.entry.frame = NSMakeRect(20, 300, 200, 24);
    [root addSubview:self.entry];

    self.check = [NSButton checkboxWithTitle:@"Enable sync" target:self action:@selector(toggled:)];
    [self.check setFrameOrigin:NSMakePoint(20, 270)];
    [root addSubview:self.check];
    NSButton *r1 = [NSButton radioButtonWithTitle:@"Daily" target:self action:@selector(radio:)];
    NSButton *r2 = [NSButton radioButtonWithTitle:@"Weekly" target:self action:@selector(radio:)];
    [r1 setFrameOrigin:NSMakePoint(20, 244)];
    [r2 setFrameOrigin:NSMakePoint(100, 244)];
    r1.state = NSControlStateValueOn;
    [root addSubview:r1];
    [root addSubview:r2];

    self.slider = [NSSlider sliderWithValue:25 minValue:0 maxValue:100 target:self action:@selector(slid:)];
    self.slider.frame = NSMakeRect(20, 210, 200, 24);
    [root addSubview:self.slider];

    self.progress = [[NSProgressIndicator alloc] initWithFrame:NSMakeRect(20, 180, 200, 20)];
    self.progress.indeterminate = NO;
    self.progress.minValue = 0;
    self.progress.maxValue = 100;
    self.progress.doubleValue = 25;
    [root addSubview:self.progress];

    self.popup = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(20, 140, 200, 26) pullsDown:NO];
    [self.popup addItemsWithTitles:@[@"Small", @"Medium", @"Large"]];
    [self.popup selectItemAtIndex:1];
    [root addSubview:self.popup];

    NSButton *go = [NSButton buttonWithTitle:@"Apply" target:self action:@selector(apply:)];
    [go setFrameOrigin:NSMakePoint(20, 100)];
    [root addSubview:go];

    self.status = [NSTextField labelWithString:@"Ready."];
    self.status.textColor = [NSColor systemGrayColor];
    self.status.frame = NSMakeRect(20, 20, 300, 20);
    [root addSubview:self.status];

    NSBox *box = [[NSBox alloc] initWithFrame:NSMakeRect(250, 170, 290, 190)];
    box.title = @"This week";
    ChartView *chart = [[ChartView alloc] initWithFrame:NSMakeRect(0, 0, 270, 150)];
    chart.values = @[@0.3, @0.8, @0.55, @0.95, @0.4];
    box.contentView = chart;
    [root addSubview:box];

    NSImage *icon = [NSImage imageWithSize:NSMakeSize(64, 64) flipped:NO drawingHandler:^BOOL(NSRect r) {
        [[NSColor systemTealColor] setFill];
        [[NSBezierPath bezierPathWithOvalInRect:NSInsetRect(r, 2, 2)] fill];
        [[NSColor whiteColor] setFill];
        [[NSBezierPath bezierPathWithRect:NSMakeRect(24, 14, 16, 36)] fill];
        return YES;
    }];
    NSImageView *iv = [NSImageView imageViewWithImage:icon];
    [iv setFrameOrigin:NSMakePoint(260, 80)];
    [root addSubview:iv];
    printf("image: %gx%g view=%gx%g\n", icon.size.width, icon.size.height, iv.frame.size.width, iv.frame.size.height);

    printf("controls: label-sized=%d button=%s check-type-ok=%d popup=%s slider=%.0f entry=%s\n",
           NSWidth(heading.frame) > 0 && !heading.isEditable, go.title.UTF8String, self.check.state == NSControlStateValueOff,
           self.popup.titleOfSelectedItem.UTF8String, self.slider.doubleValue, self.entry.stringValue.UTF8String);
    NSColor *blue = [[NSColor systemBlueColor] colorWithAlphaComponent:0.5];
    printf("colors: blue.alpha=%.1f label=%d secondary=%d weight-font=%d\n", blue.alphaComponent,
           [NSColor labelColor] != nil, [NSColor secondaryLabelColor] != nil,
           [NSFont systemFontOfSize:13 weight:NSFontWeightSemibold] != nil);

    [self.window makeKeyAndOrderFront:nil];

    /* Drive the UI the way a user would. */
    [self.check performClick:nil];
    [r2 performClick:nil];
    self.slider.doubleValue = 60;
    [self.slider sendAction:self.slider.action to:self.slider.target];
    [self.popup selectItemWithTitle:@"Large"];
    self.entry.stringValue = @"edited";
    [go performClick:nil];
    [NSApp sendAction:@selector(openRecent:) to:self from:[recentItem(file) itemAtIndex:1]];

    /* A modal alert, dismissed by a timer that runs in the modal run-loop mode. */
    NSAlert *alert = [NSAlert new];
    alert.messageText = @"Replace existing file?";
    alert.informativeText = @"A file with this name already exists.";
    alert.alertStyle = NSAlertStyleWarning;
    [alert addButtonWithTitle:@"Replace"];
    [alert addButtonWithTitle:@"Cancel"];
    NSTimer *dismiss = [NSTimer timerWithTimeInterval:0.5 repeats:NO block:^(NSTimer *t) {
        [NSApp stopModalWithCode:NSAlertSecondButtonReturn];
    }];
    [[NSRunLoop currentRunLoop] addTimer:dismiss forMode:NSModalPanelRunLoopMode];
    NSModalResponse resp = [alert runModal];
    printf("alert: buttons=%lu response=%s\n", (unsigned long)alert.buttons.count,
           resp == NSAlertSecondButtonReturn ? "cancel" : resp == NSAlertFirstButtonReturn ? "replace" : "other");

    [NSTimer scheduledTimerWithTimeInterval:0.05 target:self selector:@selector(tick:) userInfo:nil repeats:YES];
}

- (void)toggled:(NSButton *)sender { printf("checkbox: %s\n", sender.state == NSControlStateValueOn ? "on" : "off"); }
- (void)radio:(NSButton *)sender { printf("radio: %s\n", sender.title.UTF8String); }
- (void)slid:(NSSlider *)sender {
    self.progress.doubleValue = sender.doubleValue;
    printf("slider: %.0f progress=%.0f\n", sender.doubleValue, self.progress.doubleValue);
}
- (void)apply:(id)sender {
    self.status.stringValue = [NSString stringWithFormat:@"Applied %@ / %@", self.popup.titleOfSelectedItem, self.entry.stringValue];
    printf("apply: %s\n", self.status.stringValue.UTF8String);
}
- (void)save:(id)sender { printf("save\n"); }
- (void)openRecent:(NSMenuItem *)sender { printf("open recent: %s\n", [sender.representedObject UTF8String]); }
- (void)tick:(NSTimer *)t {
    if (++self.ticks < 3) return;
    [t invalidate];
    printf("ticks=%d\nREADY\n", self.ticks);
    fflush(stdout);
    const char *hold = getenv("MACBOX_HOLD_SECONDS");
    [self performSelector:@selector(quit) withObject:nil afterDelay:hold ? atof(hold) : 2.0];
}
- (void)quit {
    printf("quitting\n");
    fflush(stdout);
    [NSApp terminate:nil];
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
