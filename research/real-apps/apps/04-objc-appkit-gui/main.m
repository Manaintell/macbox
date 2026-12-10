// 04-objc-appkit-gui: a typical small Objective-C AppKit app, built with the real macOS SDK.
// Window + text field + "Add"/"Clear" buttons + a view-based NSTableView + a main menu
// (app menu with Quit, an "Items" menu with "Add Sample"). No nib: ibtool needs Xcode.
// Every user action prints a MACBOX_EVENT line so a driver can check it by machine.
//
// Layout (content view, Cocoa coordinates, content size 600x400):
//   text field  (20,340) 360x24      Add button (390,338) 90x28   Clear (490,338) 90x28
//   table       (20,60)  560x260     status label (20,20) 560x24
#import <Cocoa/Cocoa.h>

static void trace(const char *s) { if (getenv("REALAPPS_TRACE")) { fprintf(stderr, "MACBOX_TRACE %s\n", s); fflush(stderr); } }
static void emit(NSString *s) {
    printf("MACBOX_EVENT %s\n", s.UTF8String);
    fflush(stdout);
}

@interface AppDelegate : NSObject <NSApplicationDelegate, NSTableViewDataSource, NSTableViewDelegate>
@property (strong) NSWindow *window;
@property (strong) NSTextField *input;
@property (strong) NSTextField *status;
@property (strong) NSTableView *table;
@property (strong) NSMutableArray<NSString *> *items;
@end

@implementation AppDelegate

- (void)buildMenu {
    NSMenu *main = [NSMenu new];
    NSMenuItem *appItem = [NSMenuItem new];
    [main addItem:appItem];
    NSMenu *appMenu = [[NSMenu alloc] initWithTitle:@"RealApps"];
    [appMenu addItemWithTitle:@"About RealApps" action:@selector(orderFrontStandardAboutPanel:) keyEquivalent:@""];
    [appMenu addItem:[NSMenuItem separatorItem]];
    [appMenu addItemWithTitle:@"Quit RealApps" action:@selector(terminate:) keyEquivalent:@"q"];
    appItem.submenu = appMenu;

    NSMenuItem *itemsItem = [NSMenuItem new];
    [main addItem:itemsItem];
    NSMenu *itemsMenu = [[NSMenu alloc] initWithTitle:@"Items"];
    NSMenuItem *sample = [itemsMenu addItemWithTitle:@"Add Sample" action:@selector(addSample:) keyEquivalent:@"n"];
    sample.target = self;
    NSMenuItem *clear = [itemsMenu addItemWithTitle:@"Clear All" action:@selector(clearAll:) keyEquivalent:@"k"];
    clear.target = self;
    itemsItem.submenu = itemsMenu;
    NSApp.mainMenu = main;
}

- (NSTextField *)labelWithFrame:(NSRect)r text:(NSString *)t {
    NSTextField *l = [[NSTextField alloc] initWithFrame:r];
    l.stringValue = t;
    l.editable = NO;
    l.bezeled = NO;
    l.drawsBackground = NO;
    return l;
}

- (void)applicationDidFinishLaunching:(NSNotification *)note {
    trace("didFinishLaunching");
    self.items = [NSMutableArray arrayWithObjects:@"Milk", @"Eggs", @"Bread", nil];
    if (!getenv("REALAPPS_NO_MENU")) [self buildMenu];
    trace("menu built");

    self.window = [[NSWindow alloc] initWithContentRect:NSMakeRect(100, 100, 600, 400)
                                              styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable |
                                                        NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable
                                                backing:NSBackingStoreBuffered
                                                  defer:NO];
    self.window.title = @"RealApps ObjC AppKit";
    trace("window created");
    NSView *cv = self.window.contentView;

    self.input = [[NSTextField alloc] initWithFrame:NSMakeRect(20, 340, 360, 24)];
    self.input.placeholderString = @"New item";
    [cv addSubview:self.input];

    trace("input added");
    NSButton *add = [NSButton buttonWithTitle:@"Add" target:self action:@selector(addItem:)];
    trace("button created");
    add.frame = NSMakeRect(390, 338, 90, 28);
    add.keyEquivalent = @"\r";
    [cv addSubview:add];
    NSButton *clr = [NSButton buttonWithTitle:@"Clear" target:self action:@selector(clearAll:)];
    clr.frame = NSMakeRect(490, 338, 90, 28);
    [cv addSubview:clr];

    trace("buttons added");
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(20, 60, 560, 260)];
    scroll.hasVerticalScroller = YES;
    scroll.borderType = NSBezelBorder;
    trace("scroll created");
    self.table = [[NSTableView alloc] initWithFrame:scroll.bounds];
    trace("table created");
    NSTableColumn *col = [[NSTableColumn alloc] initWithIdentifier:@"name"];
    col.title = @"Item";
    col.width = 400;
    [self.table addTableColumn:col];
    NSTableColumn *col2 = [[NSTableColumn alloc] initWithIdentifier:@"len"];
    col2.title = @"Length";
    col2.width = 120;
    [self.table addTableColumn:col2];
    trace("columns added");
    self.table.dataSource = self;
    self.table.delegate = self;
    trace("delegate set");
    scroll.documentView = self.table;
    [cv addSubview:scroll];
    trace("table added");

    self.status = [self labelWithFrame:NSMakeRect(20, 20, 560, 24) text:@"3 items"];
    [cv addSubview:self.status];

    [self.window makeKeyAndOrderFront:nil];
    trace("ordered front");
    [self.window makeFirstResponder:self.input];
    [NSApp activateIgnoringOtherApps:YES];
    emit([NSString stringWithFormat:@"window-shown title=\"%@\" rows=%ld", self.window.title, (long)self.table.numberOfRows]);
}

- (void)refresh:(NSString *)why {
    [self.table reloadData];
    self.status.stringValue = [NSString stringWithFormat:@"%lu items", (unsigned long)self.items.count];
    emit([NSString stringWithFormat:@"%@ count=%lu rows=%ld last=\"%@\"", why, (unsigned long)self.items.count,
                                    (long)self.table.numberOfRows, self.items.lastObject ?: @""]);
}

- (void)addItem:(id)sender {
    NSString *t = [self.input.stringValue stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet];
    if (t.length == 0) { emit(@"add-ignored empty"); return; }
    [self.items addObject:t];
    self.input.stringValue = @"";
    [self refresh:@"add"];
}
- (void)addSample:(id)sender { [self.items addObject:@"Sample"]; [self refresh:@"menu-add-sample"]; }
- (void)clearAll:(id)sender { [self.items removeAllObjects]; [self refresh:@"clear"]; }

// NSTableViewDataSource / Delegate (view-based)
- (NSInteger)numberOfRowsInTableView:(NSTableView *)tv { return (NSInteger)self.items.count; }
- (NSView *)tableView:(NSTableView *)tv viewForTableColumn:(NSTableColumn *)col row:(NSInteger)row {
    NSTextField *cell = [tv makeViewWithIdentifier:col.identifier owner:self];
    if (!cell) {
        cell = [self labelWithFrame:NSMakeRect(0, 0, col.width, 18) text:@""];
        cell.identifier = col.identifier;
    }
    NSString *s = self.items[(NSUInteger)row];
    cell.stringValue = [col.identifier isEqualToString:@"name"] ? s : [NSString stringWithFormat:@"%lu", (unsigned long)s.length];
    return cell;
}
- (void)tableViewSelectionDidChange:(NSNotification *)n {
    NSInteger r = self.table.selectedRow;
    emit([NSString stringWithFormat:@"select row=%ld value=\"%@\"", (long)r, r >= 0 ? self.items[(NSUInteger)r] : @""]);
}
- (BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication *)a { return YES; }
@end

int main(int argc, const char *argv[]) {
    @autoreleasepool {
        NSApplication *app = [NSApplication sharedApplication];
        app.activationPolicy = NSApplicationActivationPolicyRegular;
        AppDelegate *d = [AppDelegate new];
        app.delegate = d;
        trace("run");
        [app run];
    }
    return 0;
}
