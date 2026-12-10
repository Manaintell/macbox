// Typical UIKit sample (written for the coverage survey): settings screen in a tab bar app.
#import <UIKit/UIKit.h>
@interface SettingsViewController : UITableViewController
@property (nonatomic, strong) UISwitch *notifications;
@property (nonatomic, strong) UISlider *volume;
@property (nonatomic, strong) UISegmentedControl *theme;
@end
@implementation SettingsViewController
- (instancetype)init {
    self = [super initWithStyle:UITableViewStyleInsetGrouped];
    self.tabBarItem = [[UITabBarItem alloc] initWithTitle:@"Settings" image:[UIImage systemImageNamed:@"gear"] tag:1];
    return self;
}
- (void)viewDidLoad {
    [super viewDidLoad];
    self.notifications = [[UISwitch alloc] init];
    self.notifications.on = [[NSUserDefaults standardUserDefaults] boolForKey:@"notifications"];
    [self.notifications addTarget:self action:@selector(toggled:) forControlEvents:UIControlEventValueChanged];
    self.volume = [[UISlider alloc] init];
    self.volume.minimumValue = 0; self.volume.maximumValue = 1; self.volume.value = 0.5;
    [self.volume addTarget:self action:@selector(slid:) forControlEvents:UIControlEventValueChanged];
    self.theme = [[UISegmentedControl alloc] initWithItems:@[@"Light", @"Dark", @"Auto"]];
    self.theme.selectedSegmentIndex = 2;
    [self.theme addTarget:self action:@selector(themeChanged:) forControlEvents:UIControlEventValueChanged];
}
- (NSInteger)tableView:(UITableView *)tableView numberOfRowsInSection:(NSInteger)section { return 3; }
- (NSString *)tableView:(UITableView *)tableView titleForHeaderInSection:(NSInteger)section { return @"General"; }
- (UITableViewCell *)tableView:(UITableView *)tableView cellForRowAtIndexPath:(NSIndexPath *)indexPath {
    UITableViewCell *cell = [[UITableViewCell alloc] initWithStyle:UITableViewCellStyleDefault reuseIdentifier:nil];
    NSArray *titles = @[@"Notifications", @"Volume", @"Theme"];
    NSArray *controls = @[self.notifications, self.volume, self.theme];
    cell.textLabel.text = titles[indexPath.row];
    cell.accessoryView = controls[indexPath.row];
    cell.selectionStyle = UITableViewCellSelectionStyleNone;
    return cell;
}
- (void)toggled:(UISwitch *)s { [[NSUserDefaults standardUserDefaults] setBool:s.isOn forKey:@"notifications"]; }
- (void)slid:(UISlider *)s { NSLog(@"volume %f", s.value); }
- (void)themeChanged:(UISegmentedControl *)c {
    self.view.window.overrideUserInterfaceStyle = c.selectedSegmentIndex == 1 ? UIUserInterfaceStyleDark : UIUserInterfaceStyleLight;
}
@end
@interface TabsDelegate : UIResponder <UIApplicationDelegate>
@property (nonatomic, strong) UIWindow *window;
@end
@implementation TabsDelegate
- (BOOL)application:(UIApplication *)app didFinishLaunchingWithOptions:(NSDictionary *)o {
    UITabBarController *tabs = [[UITabBarController alloc] init];
    UIViewController *home = [[UIViewController alloc] init];
    home.tabBarItem = [[UITabBarItem alloc] initWithTabBarSystemItem:UITabBarSystemItemFavorites tag:0];
    tabs.viewControllers = @[[[UINavigationController alloc] initWithRootViewController:home],
                             [[UINavigationController alloc] initWithRootViewController:[[SettingsViewController alloc] init]]];
    self.window = [[UIWindow alloc] initWithFrame:[UIScreen mainScreen].bounds];
    self.window.rootViewController = tabs;
    [self.window makeKeyAndVisible];
    return YES;
}
@end
