// uikit_scene.m - an Xcode-template-shaped app (AppDelegate + SceneDelegate, Info.plist
// UIApplicationSceneManifest, no main storyboard) whose scene shows a UITabBarController:
//   tab 0 "Home"      UINavigationController > HomeVC (SF Symbol "house"; "Push" pushes Detail
//                     with hidesBottomBarWhenPushed, "Push plain" pushes Plain without it)
//   tab 1 "Settings"  UINavigationController > SettingsVC (SF Symbol "gear")
//   tab 2 Favorites   system item, badge "3"; FavVC's orange box is pinned to the safe area.
// The delegate refuses the first selection of tab 2. Logs: "APP ...", "SCENE ...", "LIFE <name>
// <callback>", "TAB ...", "GEOM ...", "STACK ...". With a storyboard build (Info.plist
// UISceneStoryboardFile = Main, tests/make-test-nibs.py), the scene's window comes from
// Main.storyboardc and its root is NibStoryVC.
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
static NSString *R(CGRect r) { return [NSString stringWithFormat:@"%.0f,%.0f,%.0f,%.0f", r.origin.x, r.origin.y, r.size.width, r.size.height]; }
// window (UIWindow) coordinates: on this runtime toView:nil means the NSWindow's base coordinates
static CGRect W(UIView *v) { return [v convertRect:v.bounds toView:(NSView *)v.window.contentView]; }
static NSString *I(UIEdgeInsets i) { return [NSString stringWithFormat:@"%.0f,%.0f,%.0f,%.0f", i.top, i.left, i.bottom, i.right]; }

@interface LoggingVC : UIViewController
@property (nonatomic, copy) NSString *name;
@property (nonatomic, copy) NSString *lastGeom;
@end
@implementation LoggingVC
- (void)viewDidLoad { [super viewDidLoad]; say(@"LIFE %@ viewDidLoad", self.name); }
- (void)viewWillAppear:(BOOL)a { [super viewWillAppear:a]; say(@"LIFE %@ viewWillAppear", self.name); }
- (void)viewDidAppear:(BOOL)a { [super viewDidAppear:a]; say(@"LIFE %@ viewDidAppear", self.name); }
- (void)viewWillDisappear:(BOOL)a { [super viewWillDisappear:a]; say(@"LIFE %@ viewWillDisappear", self.name); }
- (void)viewDidDisappear:(BOOL)a { [super viewDidDisappear:a]; say(@"LIFE %@ viewDidDisappear", self.name); }
- (void)viewDidLayoutSubviews
{
	[super viewDidLayoutSubviews];
	NSString *g = [NSString stringWithFormat:@"GEOM %@ view=%@ safe=%@", self.name, R(W(self.view)), I(self.view.safeAreaInsets)];
	if (![g isEqual:self.lastGeom]) { self.lastGeom = g; say(@"%@", g); }
}
@end

@interface NibStoryVC : UIViewController
@property (nonatomic, weak) IBOutlet UILabel *titleLabel;
@end
@implementation NibStoryVC
- (void)viewDidLoad { [super viewDidLoad]; say(@"SB NibStoryVC viewDidLoad label=%@", self.titleLabel.text); }
@end

@interface DetailVC : LoggingVC
@end
@implementation DetailVC
- (void)viewDidLoad { [super viewDidLoad]; self.title = self.name; self.view.backgroundColor = [UIColor colorWithRed:0.85 green:1 blue:0.85 alpha:1]; }
- (void)viewDidAppear:(BOOL)a
{
	[super viewDidAppear:a];
	UITabBar *bar = self.tabBarController.tabBar;
	say(@"GEOM tabbar hidden=%d frame=%@ stack=%lu", bar.hidden, R(bar.frame), (unsigned long)self.navigationController.viewControllers.count);
}
@end

@interface HomeVC : LoggingVC
@end
@implementation HomeVC
- (void)viewDidLoad
{
	[super viewDidLoad];
	self.title = @"Home";
	self.view.backgroundColor = [UIColor whiteColor];
	UIButton *b = [UIButton buttonWithType:UIButtonTypeSystem];
	[b setTitle:@"Push" forState:UIControlStateNormal];
	b.frame = CGRectMake(96, 40, 200, 44);
	b.backgroundColor = [UIColor systemBlueColor];
	[b setTitleColor:[UIColor whiteColor] forState:UIControlStateNormal];
	[b addTarget:self action:@selector(push:) forControlEvents:UIControlEventTouchUpInside];
	[self.view addSubview:b];
	UIButton *p = [UIButton buttonWithType:UIButtonTypeSystem];
	[p setTitle:@"Push plain" forState:UIControlStateNormal];
	p.frame = CGRectMake(96, 120, 200, 44);
	[p addTarget:self action:@selector(pushPlain:) forControlEvents:UIControlEventTouchUpInside];
	[self.view addSubview:p];
}
- (void)viewDidAppear:(BOOL)a
{
	[super viewDidAppear:a];
	UITabBar *bar = self.tabBarController.tabBar;
	say(@"GEOM navbar frame=%@ tabbar frame=%@ hidden=%d items=%lu selected=%@",
	    R(W(self.navigationController.navigationBar)),
	    R(W(bar)), bar.hidden, (unsigned long)bar.items.count, bar.selectedItem.title);
}
- (void)push:(id)s
{
	DetailVC *d = [DetailVC new]; d.name = @"Detail"; d.hidesBottomBarWhenPushed = YES;
	[self.navigationController pushViewController:d animated:NO];
}
- (void)pushPlain:(id)s
{
	DetailVC *d = [DetailVC new]; d.name = @"Plain";
	[self.navigationController pushViewController:d animated:NO];
}
@end

@interface FavVC : LoggingVC
@property (nonatomic, strong) UIView *box;
@end
@implementation FavVC
- (void)viewDidLoad
{
	[super viewDidLoad];
	self.view.backgroundColor = [UIColor whiteColor];
	self.box = [UIView new];
	self.box.backgroundColor = [UIColor systemOrangeColor];
	self.box.translatesAutoresizingMaskIntoConstraints = NO;
	[self.view addSubview:self.box];
	UILayoutGuide *g = self.view.safeAreaLayoutGuide;
	[NSLayoutConstraint activateConstraints:@[
		[self.box.topAnchor constraintEqualToAnchor:g.topAnchor],
		[self.box.bottomAnchor constraintEqualToAnchor:g.bottomAnchor],
		[self.box.leadingAnchor constraintEqualToAnchor:g.leadingAnchor constant:20],
		[self.box.trailingAnchor constraintEqualToAnchor:g.trailingAnchor constant:-20]]];
}
- (void)viewDidLayoutSubviews
{
	[super viewDidLayoutSubviews];
	say(@"GEOM Fav box=%@", R(W(self.box)));
}
@end

@interface SceneDelegate : UIResponder <UIWindowSceneDelegate, UITabBarControllerDelegate>
@property (nonatomic, strong) UIWindow *window;
@property (nonatomic) int vetoes;
@end
@implementation SceneDelegate
- (void)scene:(UIScene *)scene willConnectToSession:(UISceneSession *)session options:(UISceneConnectionOptions *)options
{
	say(@"SCENE willConnect class=%s role=%@ config=\"%@\" delegateClass=%s state=%ld connected=%lu",
	    object_getClassName(scene), session.role, session.configuration.name, class_getName(session.configuration.delegateClass),
	    (long)scene.activationState, (unsigned long)[UIApplication sharedApplication].connectedScenes.count);
	if (self.window) { say(@"SCENE storyboard window root=%s", object_getClassName(self.window.rootViewController)); return; }
	UIWindowScene *ws = (UIWindowScene *)scene;
	self.window = [[UIWindow alloc] initWithWindowScene:ws];
	UITabBarController *tabs = [UITabBarController new];
	tabs.delegate = self;
	HomeVC *home = [HomeVC new]; home.name = @"Home";
	home.tabBarItem = [[UITabBarItem alloc] initWithTitle:@"Home" image:[UIImage systemImageNamed:@"house"] tag:0];
	LoggingVC *settings = [LoggingVC new]; settings.name = @"Settings"; settings.title = @"Settings";
	settings.tabBarItem = [[UITabBarItem alloc] initWithTitle:@"Settings" image:[UIImage systemImageNamed:@"gear"] tag:1];
	FavVC *fav = [FavVC new]; fav.name = @"Fav";
	fav.tabBarItem = [[UITabBarItem alloc] initWithTabBarSystemItem:UITabBarSystemItemFavorites tag:2];
	fav.tabBarItem.badgeValue = @"3";
	tabs.viewControllers = @[[[UINavigationController alloc] initWithRootViewController:home],
	                         [[UINavigationController alloc] initWithRootViewController:settings], fav];
	self.window.rootViewController = tabs;
	[self.window makeKeyAndVisible];
	say(@"SCENE window frame=%@ screen=%@ safe=%@ inScene=%d sceneWindows=%lu symbols=%d,%d",
	    R(self.window.frame), R([UIScreen mainScreen].bounds), I(self.window.safeAreaInsets),
	    self.window.windowScene == ws, (unsigned long)ws.windows.count,
	    home.tabBarItem.image != nil, settings.tabBarItem.image != nil);
}
- (void)sceneWillEnterForeground:(UIScene *)scene { say(@"SCENE willEnterForeground state=%ld", (long)scene.activationState); }
- (void)sceneDidBecomeActive:(UIScene *)scene { say(@"SCENE didBecomeActive state=%ld", (long)scene.activationState); }
- (void)sceneWillResignActive:(UIScene *)scene { say(@"SCENE willResignActive"); }
- (BOOL)tabBarController:(UITabBarController *)t shouldSelectViewController:(UIViewController *)vc
{
	NSUInteger i = [t.viewControllers indexOfObject:vc];
	BOOL ok = !(i == 2 && self.vetoes++ == 0);
	say(@"TAB shouldSelect %lu -> %s", (unsigned long)i, ok ? "YES" : "NO");
	return ok;
}
- (void)tabBarController:(UITabBarController *)t didSelectViewController:(UIViewController *)vc
{
	say(@"TAB didSelect %lu selectedIndex=%lu", (unsigned long)[t.viewControllers indexOfObject:vc], (unsigned long)t.selectedIndex);
	if ([vc isKindOfClass:[UINavigationController class]]) say(@"STACK depth %lu", (unsigned long)[(UINavigationController *)vc viewControllers].count);
}
@end

@interface AppDelegate : UIResponder <UIApplicationDelegate>
@end
@implementation AppDelegate
- (BOOL)application:(UIApplication *)application didFinishLaunchingWithOptions:(NSDictionary *)launchOptions
{
	say(@"APP didFinishLaunching connected=%lu", (unsigned long)application.connectedScenes.count);
	return YES;
}
- (UISceneConfiguration *)application:(UIApplication *)application configurationForConnectingSceneSession:(UISceneSession *)session options:(UISceneConnectionOptions *)options
{
	say(@"APP configurationForConnecting role=%@", session.role);
	return [[UISceneConfiguration alloc] initWithName:@"Default Configuration" sessionRole:session.role];
}
@end

int main(int argc, char *argv[])
{
	NSString *appDelegateClassName;
	@autoreleasepool { appDelegateClassName = NSStringFromClass([AppDelegate class]); }
	return UIApplicationMain(argc, argv, nil, appDelegateClassName);
}
