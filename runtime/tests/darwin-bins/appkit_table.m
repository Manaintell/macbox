/* macbox darwin-bins sample app: a list/detail window -- NSScrollView holding a
 * cell-based NSTableView with a data source and delegate, sorting with
 * NSSortDescriptor, selection, adding rows, a live-updating column driven by an
 * NSTimer, selection-change notifications, and a search field filter.
 * Prints READY once the window is up, holds it for $MACBOX_HOLD_SECONDS
 * (default 2) for a screenshot, then quits.
 * Build: mac-cc -fobjc-arc -framework AppKit -o appkit_table appkit_table.m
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

@interface Task : NSObject
@property (copy) NSString *title;
@property NSInteger priority;
@property BOOL done;
@end
@implementation Task
+ (instancetype)task:(NSString *)t priority:(NSInteger)p {
    Task *x = [Task new];
    x.title = t; x.priority = p;
    return x;
}
@end

@interface Controller : NSObject <NSApplicationDelegate, NSTableViewDataSource, NSTableViewDelegate>
@property (strong) NSWindow *window;
@property (strong) NSTableView *table;
@property (strong) NSTextField *detail;
@property (strong) NSTextField *filter;
@property (strong) NSMutableArray<Task *> *all;
@property (strong) NSArray<Task *> *rows;
@property int selectionNotes;
@property int ticks;
@end

@implementation Controller
- (void)applicationDidFinishLaunching:(NSNotification *)note {
    self.all = [@[[Task task:@"Write report" priority:2], [Task task:@"Fix login bug" priority:1],
                  [Task task:@"Review PR #42" priority:3], [Task task:@"Plan sprint" priority:2],
                  [Task task:@"Update docs" priority:4]] mutableCopy];
    self.rows = self.all;

    self.window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 520, 340)
                                              styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskResizable
                                                backing:NSBackingStoreBuffered defer:NO];
    self.window.title = @"macbox tasks";
    [self.window setFrameTopLeftPoint:NSMakePoint(40, 720)];
    NSView *root = self.window.contentView;

    self.filter = [NSTextField textFieldWithString:@""];
    self.filter.placeholderString = @"Filter";
    self.filter.frame = NSMakeRect(16, 300, 200, 24);
    [root addSubview:self.filter];

    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(16, 60, 488, 230)];
    scroll.hasVerticalScroller = YES;
    scroll.borderType = NSBezelBorder;
    scroll.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;

    self.table = [[NSTableView alloc] initWithFrame:NSMakeRect(0, 0, 470, 230)];
    NSArray *cols = @[@[@"title", @"Task", @200], @[@"priority", @"Priority", @80], @[@"done", @"Done", @70]];
    for (NSArray *c in cols) {
        NSTableColumn *col = [[NSTableColumn alloc] initWithIdentifier:c[0]];
        col.title = c[1];
        col.width = [c[2] doubleValue];
        col.sortDescriptorPrototype = [NSSortDescriptor sortDescriptorWithKey:c[0] ascending:YES];
        [self.table addTableColumn:col];
    }
    self.table.usesAlternatingRowBackgroundColors = YES;
    self.table.gridStyleMask = NSTableViewSolidHorizontalGridLineMask;
    self.table.rowHeight = 20;
    self.table.allowsMultipleSelection = NO;
    self.table.dataSource = self;
    self.table.delegate = self;
    self.table.target = self;
    self.table.doubleAction = @selector(rowDoubleClicked:);
    scroll.documentView = self.table;
    [root addSubview:scroll];

    self.detail = [NSTextField labelWithString:@"No selection"];
    self.detail.frame = NSMakeRect(16, 20, 488, 24);
    [root addSubview:self.detail];

    [[NSNotificationCenter defaultCenter] addObserver:self selector:@selector(selectionNote:)
                                                 name:NSTableViewSelectionDidChangeNotification object:self.table];
    [self.table reloadData];
    printf("table: columns=%ld rows=%ld col0=%s header=%s\n", (long)self.table.numberOfColumns, (long)self.table.numberOfRows,
           self.table.tableColumns[0].identifier.UTF8String, self.table.tableColumns[1].title.UTF8String);

    [self.window makeKeyAndOrderFront:nil];

    /* sort by priority, then select a row */
    self.table.sortDescriptors = @[[NSSortDescriptor sortDescriptorWithKey:@"priority" ascending:YES],
                                   [NSSortDescriptor sortDescriptorWithKey:@"title" ascending:YES]];
    [self applySort];
    [self.table selectRowIndexes:[NSIndexSet indexSetWithIndex:2] byExtendingSelection:NO];
    printf("selected: row=%ld count=%ld\n", (long)self.table.selectedRow, (long)self.table.numberOfSelectedRows);

    /* add a row and edit through the data source */
    [self.all addObject:[Task task:@"Ship release" priority:1]];
    [self applySort];
    [self tableView:self.table setObjectValue:@YES forTableColumn:self.table.tableColumns[2] row:0];
    [self.table reloadData];
    printf("after add: rows=%ld first=%s done=%d\n", (long)self.table.numberOfRows, self.rows[0].title.UTF8String, self.rows[0].done);

    /* filter like a search field would */
    self.filter.stringValue = @"re";
    [self applyFilter];
    printf("filtered: rows=%ld\n", (long)self.table.numberOfRows);
    self.filter.stringValue = @"";
    [self applyFilter];

    [NSTimer scheduledTimerWithTimeInterval:0.1 target:self selector:@selector(tick:) userInfo:nil repeats:YES];
}

- (void)applySort {
    self.rows = [self.all sortedArrayUsingDescriptors:self.table.sortDescriptors];
    [self.table reloadData];
}
- (void)applyFilter {
    NSString *q = self.filter.stringValue;
    NSArray *base = [self.all sortedArrayUsingDescriptors:self.table.sortDescriptors];
    self.rows = q.length ? [base filteredArrayUsingPredicate:[NSPredicate predicateWithFormat:@"title CONTAINS[c] %@", q]] : base;
    [self.table reloadData];
}

/* data source */
- (NSInteger)numberOfRowsInTableView:(NSTableView *)tv { return (NSInteger)self.rows.count; }
- (id)tableView:(NSTableView *)tv objectValueForTableColumn:(NSTableColumn *)col row:(NSInteger)row {
    Task *t = self.rows[(NSUInteger)row];
    if ([col.identifier isEqualToString:@"title"]) return t.title;
    if ([col.identifier isEqualToString:@"priority"]) return [NSString stringWithFormat:@"P%ld", (long)t.priority];
    return t.done ? @"yes" : @"";
}
- (void)tableView:(NSTableView *)tv setObjectValue:(id)value forTableColumn:(NSTableColumn *)col row:(NSInteger)row {
    if ([col.identifier isEqualToString:@"done"]) self.rows[(NSUInteger)row].done = [value boolValue];
}
- (void)tableView:(NSTableView *)tv sortDescriptorsDidChange:(NSArray<NSSortDescriptor *> *)old { [self applySort]; }

/* delegate */
- (BOOL)tableView:(NSTableView *)tv shouldSelectRow:(NSInteger)row { return YES; }
- (void)tableViewSelectionDidChange:(NSNotification *)n {
    NSInteger row = self.table.selectedRow;
    self.detail.stringValue = row >= 0 ? [NSString stringWithFormat:@"Selected: %@ (P%ld)", self.rows[(NSUInteger)row].title,
                                                (long)self.rows[(NSUInteger)row].priority]
                                       : @"No selection";
    printf("delegate selection: %s\n", self.detail.stringValue.UTF8String);
}
- (void)selectionNote:(NSNotification *)n { self.selectionNotes++; }
- (void)rowDoubleClicked:(id)sender { printf("double click row %ld\n", (long)self.table.clickedRow); }

- (void)tick:(NSTimer *)t {
    self.ticks++;
    Task *top = self.rows[0];   /* the task marked done above: show a live counter on it */
    if (top.done) top.title = [NSString stringWithFormat:@"Fix login bug (%d)", self.ticks];
    [self.table reloadDataForRowIndexes:[NSIndexSet indexSetWithIndex:0] columnIndexes:[NSIndexSet indexSetWithIndex:0]];
    if (self.ticks < 3) return;
    [t invalidate];
    printf("ticks=%d first=%s notifications>=1:%d\nREADY\n", self.ticks, self.rows[0].title.UTF8String, self.selectionNotes >= 1);
    fflush(stdout);
    const char *hold = getenv("MACBOX_HOLD_SECONDS");
    [NSTimer scheduledTimerWithTimeInterval:hold ? atof(hold) : 2.0 repeats:NO block:^(NSTimer *tm) {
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
        Controller *c = [Controller new];
        app.delegate = c;
        [app run];
    }
    return 0;
}
