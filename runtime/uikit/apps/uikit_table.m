// uikit_table.m - UITableView / UITableViewCell / UITableViewController test app (plain UIKit).
//
// A UITableViewController in a UINavigationController, two sections:
//   "Fruits": 20 Subtitle cells ("Apple" .. , detail "fruit N", disclosure indicator)
//   "Vegetables": 15 Value1 cells (detail "veg N"), the selected one gets a checkmark
// Right bar "+" inserts "New K" at the top of Fruits; left bar is editButtonItem; rows delete via
// swipe or the editing control (commitEditingStyle + deleteRowsAtIndexPaths). Logs:
//   SELECT <section> <row> <title> | ROWS <fruits> <vegetables> | CELLS created <n> |
//   VISIBLE <first title> .. <last title> | DELETE <title> | INSERT <title>
// With TABLE_INVALID=1 it performs an inconsistent insert at launch and logs the exception reason.
#import <UIKit/UIKit.h>
#include <stdio.h>
#include <stdlib.h>

static void say(NSString *fmt, ...) NS_FORMAT_FUNCTION(1, 2);
static void say(NSString *fmt, ...)
{
	va_list ap; va_start(ap, fmt);
	NSString *s = [[NSString alloc] initWithFormat:fmt arguments:ap];
	va_end(ap);
	printf("%s\n", [s UTF8String]); fflush(stdout);
}

static int gCellsCreated, gCellsReused;

@interface FruitsVC : UITableViewController
@property (nonatomic, strong) NSMutableArray *fruits, *vegetables;
@property (nonatomic) NSInteger checked;
@property (nonatomic) int added;
@end

@implementation FruitsVC
- (void)viewDidLoad
{
	[super viewDidLoad];
	self.title = @"Groceries";
	NSArray *f = @[@"Apple", @"Banana", @"Cherry", @"Date", @"Elderberry", @"Fig", @"Grape", @"Honeydew", @"Kiwi", @"Lemon",
		@"Mango", @"Nectarine", @"Orange", @"Papaya", @"Quince", @"Raspberry", @"Strawberry", @"Tangerine", @"Ugli", @"Watermelon"];
	self.fruits = [f mutableCopy];
	self.vegetables = [NSMutableArray array];
	for (int i = 1; i <= 15; i++) [self.vegetables addObject:[NSString stringWithFormat:@"Veg %02d", i]];
	self.checked = -1;
	self.navigationItem.rightBarButtonItem = [[UIBarButtonItem alloc] initWithBarButtonSystemItem:UIBarButtonSystemItemAdd target:self action:@selector(add:)];
	self.navigationItem.leftBarButtonItem = self.editButtonItem;
	[self logRows];
	if (getenv("TABLE_INVALID")) {
		@try {
			[self.tableView insertRowsAtIndexPaths:@[[NSIndexPath indexPathForRow:0 inSection:0]] withRowAnimation:UITableViewRowAnimationAutomatic];
			say(@"INVALID no exception");
		} @catch (NSException *e) {
			say(@"INVALID %@: %@", e.name, [e.reason substringToIndex:MIN((NSUInteger)60, e.reason.length)]);
		}
	}
}
- (void)logRows { say(@"ROWS %lu %lu", (unsigned long)self.fruits.count, (unsigned long)self.vegetables.count); }
- (NSInteger)numberOfSectionsInTableView:(UITableView *)tv { return 2; }
- (NSInteger)tableView:(UITableView *)tv numberOfRowsInSection:(NSInteger)s { return s == 0 ? self.fruits.count : self.vegetables.count; }
- (NSString *)tableView:(UITableView *)tv titleForHeaderInSection:(NSInteger)s { return s == 0 ? @"Fruits" : @"Vegetables"; }
- (UITableViewCell *)tableView:(UITableView *)tv cellForRowAtIndexPath:(NSIndexPath *)ip
{
	NSString *rid = ip.section == 0 ? @"fruit" : @"veg";
	UITableViewCell *c = [tv dequeueReusableCellWithIdentifier:rid];
	if (c != nil) gCellsReused++;
	if (c == nil) {
		c = [[UITableViewCell alloc] initWithStyle:ip.section == 0 ? UITableViewCellStyleSubtitle : UITableViewCellStyleValue1 reuseIdentifier:rid];
		gCellsCreated++;
		say(@"CELLS created %d", gCellsCreated);
	}
	if (ip.section == 0) {
		c.textLabel.text = self.fruits[ip.row];
		c.detailTextLabel.text = [NSString stringWithFormat:@"fruit %ld", (long)ip.row + 1];
		c.accessoryType = UITableViewCellAccessoryDisclosureIndicator;
	} else {
		c.textLabel.text = self.vegetables[ip.row];
		c.detailTextLabel.text = [NSString stringWithFormat:@"veg %ld", (long)ip.row + 1];
		c.accessoryType = ip.row == self.checked ? UITableViewCellAccessoryCheckmark : UITableViewCellAccessoryNone;
	}
	return c;
}
- (void)tableView:(UITableView *)tv didSelectRowAtIndexPath:(NSIndexPath *)ip
{
	NSString *t = ip.section == 0 ? self.fruits[ip.row] : self.vegetables[ip.row];
	say(@"SELECT %ld %ld %@", (long)ip.section, (long)ip.row, t);
	if (ip.section == 1) {
		NSInteger old = self.checked;
		self.checked = ip.row;
		NSMutableArray *reload = [NSMutableArray arrayWithObject:ip];
		if (old >= 0 && old != ip.row) [reload addObject:[NSIndexPath indexPathForRow:old inSection:1]];
		[tv reloadRowsAtIndexPaths:reload withRowAnimation:UITableViewRowAnimationNone];
	}
	[tv deselectRowAtIndexPath:ip animated:YES];
}
- (void)tableView:(UITableView *)tv commitEditingStyle:(UITableViewCellEditingStyle)style forRowAtIndexPath:(NSIndexPath *)ip
{
	if (style != UITableViewCellEditingStyleDelete) return;
	NSMutableArray *a = ip.section == 0 ? self.fruits : self.vegetables;
	say(@"DELETE %@", a[ip.row]);
	[a removeObjectAtIndex:ip.row];
	[tv deleteRowsAtIndexPaths:@[ip] withRowAnimation:UITableViewRowAnimationAutomatic];
	[self logRows];
}
- (void)add:(id)sender
{
	self.added++;
	NSString *t = [NSString stringWithFormat:@"New %d", self.added];
	[self.fruits insertObject:t atIndex:0];
	[self.tableView insertRowsAtIndexPaths:@[[NSIndexPath indexPathForRow:0 inSection:0]] withRowAnimation:UITableViewRowAnimationAutomatic];
	[self.tableView scrollToRowAtIndexPath:[NSIndexPath indexPathForRow:0 inSection:0] atScrollPosition:UITableViewScrollPositionTop animated:YES];
	say(@"INSERT %@", t);
	[self logRows];
}
- (void)scrollViewDidEndDragging:(UIScrollView *)sv willDecelerate:(BOOL)d
{
	NSArray *v = [self.tableView indexPathsForVisibleRows];
	UITableViewCell *first = [self.tableView cellForRowAtIndexPath:v.firstObject], *last = [self.tableView cellForRowAtIndexPath:v.lastObject];
	say(@"VISIBLE %@ .. %@ offset %.0f", first.textLabel.text, last.textLabel.text, sv.contentOffset.y);
	say(@"REUSE created %d reused %d", gCellsCreated, gCellsReused);
}
- (void)setEditing:(BOOL)e animated:(BOOL)a { [super setEditing:e animated:a]; say(@"EDITING %d", e); }
@end

@interface AppDelegate : UIResponder <UIApplicationDelegate>
@property (nonatomic, strong) UIWindow *window;
@end
@implementation AppDelegate
- (BOOL)application:(UIApplication *)app didFinishLaunchingWithOptions:(NSDictionary *)opts
{
	self.window = [[UIWindow alloc] initWithFrame:[[UIScreen mainScreen] bounds]];
	FruitsVC *vc = [[FruitsVC alloc] initWithStyle:UITableViewStylePlain];
	self.window.rootViewController = [[UINavigationController alloc] initWithRootViewController:vc];
	[self.window makeKeyAndVisible];
	say(@"READY");
	return YES;
}
@end

int main(int argc, char *argv[])
{
	@autoreleasepool { return UIApplicationMain(argc, argv, nil, @"AppDelegate"); }
}
