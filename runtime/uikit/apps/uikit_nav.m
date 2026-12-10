// uikit_nav.m - UINavigationController + UIViewController lifecycle test app (plain UIKit source).
//
// Root "Inbox" (large blue "Open detail" button, right bar button "Add" that counts taps, left
// "Edit" = editButtonItem) -> push "Detail" (title set in viewDidLoad, a "Deeper" button and a
// right "Done" bar button that pops to root) -> push "Level 3". Every lifecycle callback is
// logged as "LIFE <title> <callback>", bar button actions as "ACTION ...", the stack as
// "STACK <titles>". Window: [UIScreen mainScreen].bounds (390x750 under run-uikit-app.sh).
#import <UIKit/UIKit.h>
#include <stdio.h>

static void say(NSString *fmt, ...) NS_FORMAT_FUNCTION(1, 2);
static void say(NSString *fmt, ...)
{
	va_list ap; va_start(ap, fmt);
	NSString *s = [[NSString alloc] initWithFormat:fmt arguments:ap];
	va_end(ap);
	printf("%s\n", [s UTF8String]); fflush(stdout);
}

@interface LoggingVC : UIViewController
@property (nonatomic, copy) NSString *name;
@end
@implementation LoggingVC
- (void)viewDidLoad { [super viewDidLoad]; say(@"LIFE %@ viewDidLoad", self.name); self.view.backgroundColor = [UIColor whiteColor]; }
- (void)viewWillAppear:(BOOL)a { [super viewWillAppear:a]; say(@"LIFE %@ viewWillAppear", self.name); }
- (void)viewDidAppear:(BOOL)a { [super viewDidAppear:a]; say(@"LIFE %@ viewDidAppear", self.name); }
- (void)viewWillDisappear:(BOOL)a { [super viewWillDisappear:a]; say(@"LIFE %@ viewWillDisappear", self.name); }
- (void)viewDidDisappear:(BOOL)a { [super viewDidDisappear:a]; say(@"LIFE %@ viewDidDisappear", self.name); }
- (void)logStack
{
	NSMutableArray *t = [NSMutableArray array];
	for (UIViewController *vc in self.navigationController.viewControllers) [t addObject:vc.title ?: @"?"];
	say(@"STACK %@", [t componentsJoinedByString:@" > "]);
}
@end

@interface Level3VC : LoggingVC
@end
@implementation Level3VC
- (void)viewDidLoad
{
	[super viewDidLoad];
	self.title = @"Level 3";
	self.view.backgroundColor = [UIColor colorWithRed:1 green:0.95 blue:0.85 alpha:1];
	UILabel *l = [[UILabel alloc] initWithFrame:CGRectMake(20, 40, 350, 30)];
	l.text = @"Third level";
	l.textAlignment = NSTextAlignmentCenter;
	[self.view addSubview:l];
}
@end

@interface DetailVC : LoggingVC
@end
@implementation DetailVC
- (void)viewDidLoad
{
	[super viewDidLoad];
	self.title = @"Detail";
	self.view.backgroundColor = [UIColor colorWithRed:0.9 green:1 blue:0.9 alpha:1];
	self.navigationItem.rightBarButtonItem = [[UIBarButtonItem alloc] initWithBarButtonSystemItem:UIBarButtonSystemItemDone target:self action:@selector(done:)];
	UIButton *b = [UIButton buttonWithType:UIButtonTypeSystem];
	[b setTitle:@"Deeper" forState:UIControlStateNormal];
	b.frame = CGRectMake(95, 100, 200, 60);
	b.backgroundColor = [UIColor colorWithWhite:0.92 alpha:1];
	[b addTarget:self action:@selector(deeper:) forControlEvents:UIControlEventTouchUpInside];
	[self.view addSubview:b];
}
- (void)deeper:(id)s
{
	Level3VC *vc = [Level3VC new];
	vc.name = @"Level3";
	[self.navigationController pushViewController:vc animated:YES];
	[self logStack];
}
- (void)done:(id)s
{
	say(@"ACTION done");
	[self.navigationController popToRootViewControllerAnimated:YES];
	say(@"STACK depth %lu", (unsigned long)[[[[UIApplication sharedApplication] keyWindow] rootViewController] childViewControllers].count);
}
@end

@interface RootVC : LoggingVC
@property (nonatomic) int adds;
@property (nonatomic, strong) UILabel *status;
@end
@implementation RootVC
- (void)viewDidLoad
{
	[super viewDidLoad];
	self.view.backgroundColor = [UIColor whiteColor];
	self.navigationItem.rightBarButtonItem = [[UIBarButtonItem alloc] initWithBarButtonSystemItem:UIBarButtonSystemItemAdd target:self action:@selector(add:)];
	self.navigationItem.leftBarButtonItem = self.editButtonItem;
	UIButton *b = [UIButton buttonWithType:UIButtonTypeCustom];
	[b setTitle:@"Open detail" forState:UIControlStateNormal];
	b.backgroundColor = [UIColor systemBlueColor];
	b.frame = CGRectMake(45, 100, 300, 70);
	[b addTarget:self action:@selector(open:) forControlEvents:UIControlEventTouchUpInside];
	[self.view addSubview:b];
	self.status = [[UILabel alloc] initWithFrame:CGRectMake(20, 200, 350, 30)];
	self.status.text = @"adds 0";
	[self.view addSubview:self.status];
}
- (void)add:(id)sender { self.adds++; self.status.text = [NSString stringWithFormat:@"adds %d", self.adds]; say(@"ACTION add %d", self.adds); }
- (void)setEditing:(BOOL)editing animated:(BOOL)animated
{
	[super setEditing:editing animated:animated];
	say(@"ACTION editing %d button %@", editing, self.editButtonItem.title);
}
- (void)open:(id)sender
{
	DetailVC *d = [DetailVC new];
	d.name = @"Detail";
	say(@"ACTION push");
	[self.navigationController pushViewController:d animated:YES];
	[self logStack];
}
@end

@interface AppDelegate : UIResponder <UIApplicationDelegate, UINavigationControllerDelegate>
@property (nonatomic, strong) UIWindow *window;
@end
@implementation AppDelegate
- (BOOL)application:(UIApplication *)app didFinishLaunchingWithOptions:(NSDictionary *)opts
{
	self.window = [[UIWindow alloc] initWithFrame:[[UIScreen mainScreen] bounds]];
	RootVC *root = [RootVC new];
	root.name = @"Inbox";
	root.title = @"Inbox";
	UINavigationController *nav = [[UINavigationController alloc] initWithRootViewController:root];
	nav.delegate = self;
	self.window.rootViewController = nav;
	[self.window makeKeyAndVisible];
	say(@"READY window %.0fx%.0f", self.window.bounds.size.width, self.window.bounds.size.height);
	return YES;
}
- (void)navigationController:(UINavigationController *)nc willShowViewController:(UIViewController *)vc animated:(BOOL)a { say(@"NAV willShow %@", vc.title); }
- (void)navigationController:(UINavigationController *)nc didShowViewController:(UIViewController *)vc animated:(BOOL)a { say(@"NAV didShow %@", vc.title); }
@end

int main(int argc, char *argv[])
{
	@autoreleasepool { return UIApplicationMain(argc, argv, nil, @"AppDelegate"); }
}
