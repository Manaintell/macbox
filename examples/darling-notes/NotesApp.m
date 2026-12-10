// macbox demo: a small AppKit "notes" app, compiled on Linux with mac-cc, run under Darling.
#import <AppKit/AppKit.h>
#include <stdio.h>

@interface Banner : NSView
@end
@implementation Banner
- (void)drawRect:(NSRect)r {
    [[NSColor colorWithCalibratedRed:0.20 green:0.45 blue:0.95 alpha:1.0] setFill];
    NSRectFill([self bounds]);
}
@end

@interface Controller : NSObject
@property (strong) NSTextField *input;
@property (strong) NSTextField *list;
@property (strong) NSTextField *count;
@property (strong) NSMutableArray *notes;
@end

@implementation Controller
- (void)refresh {
    NSString *joined = self.notes.count ? [self.notes componentsJoinedByString:@"\n"] : @"(no notes yet)";
    [self.list setStringValue:joined];
    [self.count setStringValue:[NSString stringWithFormat:@"Notes: %lu", (unsigned long)self.notes.count]];
}
- (void)add:(id)sender {
    NSString *t = [self.input stringValue];
    if (t.length == 0) return;
    [self.notes addObject:[NSString stringWithFormat:@"%lu. %@", (unsigned long)self.notes.count + 1, t]];
    [self.input setStringValue:@""];
    printf("ADD %s\n", [t UTF8String]); fflush(stdout);
    [self refresh];
}
- (void)clear:(id)sender {
    [self.notes removeAllObjects];
    printf("CLEAR\n"); fflush(stdout);
    [self refresh];
}
@end

static NSTextField *label(NSString *s, NSRect f, CGFloat size, BOOL bold) {
    NSTextField *l = [[NSTextField alloc] initWithFrame:f];
    l.stringValue = s; l.editable = NO; l.selectable = NO; l.bezeled = NO; l.bordered = NO; l.drawsBackground = NO;
    l.font = bold ? [NSFont boldSystemFontOfSize:size] : [NSFont systemFontOfSize:size];
    return l;
}

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        NSWindow *w = [[NSWindow alloc] initWithContentRect:NSMakeRect(80, 80, 560, 420)
                                                  styleMask:(NSWindowStyleMaskTitled | NSWindowStyleMaskClosable)
                                                    backing:NSBackingStoreBuffered defer:NO];
        w.title = @"macbox Notes";
        NSView *c = [w contentView];

        Controller *ctl = [Controller new];
        ctl.notes = [NSMutableArray array];

        Banner *banner = [[Banner alloc] initWithFrame:NSMakeRect(0, 360, 560, 60)];
        [c addSubview:banner];
        NSTextField *title = label(@"macbox Notes  -  a Mac app running on Linux", NSMakeRect(20, 378, 520, 26), 18, YES);
        title.textColor = [NSColor whiteColor];
        [c addSubview:title];

        ctl.input = [[NSTextField alloc] initWithFrame:NSMakeRect(20, 310, 340, 28)];
        [c addSubview:ctl.input];

        NSButton *add = [[NSButton alloc] initWithFrame:NSMakeRect(372, 308, 80, 32)];
        add.title = @"Add note"; add.bezelStyle = NSBezelStyleRounded; add.target = ctl; add.action = @selector(add:);
        [c addSubview:add];
        NSButton *clear = [[NSButton alloc] initWithFrame:NSMakeRect(460, 308, 80, 32)];
        clear.title = @"Clear"; clear.bezelStyle = NSBezelStyleRounded; clear.target = ctl; clear.action = @selector(clear:);
        [c addSubview:clear];

        ctl.count = label(@"Notes: 0", NSMakeRect(20, 270, 300, 24), 15, YES);
        [c addSubview:ctl.count];
        ctl.list = label(@"(no notes yet)", NSMakeRect(20, 40, 520, 220), 14, NO);
        [c addSubview:ctl.list];

        [w makeKeyAndOrderFront:nil];
        printf("window shown\n"); fflush(stdout);
        [NSApp run];
    }
    return 0;
}
