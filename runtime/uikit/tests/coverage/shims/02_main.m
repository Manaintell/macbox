// main + app delegate shim for samples/02_login_form.m (the sample has only its view controller).
#import <UIKit/UIKit.h>
@interface LoginViewController : UIViewController
@end
@interface ShimDelegate : UIResponder <UIApplicationDelegate>
@property (nonatomic, strong) UIWindow *window;
@end
@implementation ShimDelegate
- (BOOL)application:(UIApplication *)app didFinishLaunchingWithOptions:(NSDictionary *)o
{
	self.window = [[UIWindow alloc] initWithFrame:[UIScreen mainScreen].bounds];
	self.window.rootViewController = [LoginViewController new];
	[self.window makeKeyAndVisible];
	return YES;
}
@end
int main(int argc, char *argv[]) { @autoreleasepool { return UIApplicationMain(argc, argv, nil, @"ShimDelegate"); } }
