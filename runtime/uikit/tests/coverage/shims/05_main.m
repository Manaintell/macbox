// main + app delegate shim for samples/05_animation_gestures.m: the card controller, presented
// from a plain root controller so that the sample's swipe-to-dismiss has something to dismiss.
#import <UIKit/UIKit.h>
@interface CardViewController : UIViewController
@end
@interface ShimRoot : UIViewController
@end
@implementation ShimRoot
- (void)viewDidAppear:(BOOL)animated
{
	[super viewDidAppear:animated];
	static BOOL once;
	if (once) { printf("SHIM card dismissed\n"); fflush(stdout); return; }
	once = YES;
	CardViewController *card = [CardViewController new];
	card.modalPresentationStyle = UIModalPresentationFullScreen;
	[self presentViewController:card animated:NO completion:^{ printf("SHIM card presented\n"); fflush(stdout); }];
}
@end
@interface ShimDelegate : UIResponder <UIApplicationDelegate>
@property (nonatomic, strong) UIWindow *window;
@end
@implementation ShimDelegate
- (BOOL)application:(UIApplication *)app didFinishLaunchingWithOptions:(NSDictionary *)o
{
	self.window = [[UIWindow alloc] initWithFrame:[UIScreen mainScreen].bounds];
	ShimRoot *root = [ShimRoot new];
	root.view.backgroundColor = [UIColor systemYellowColor];
	self.window.rootViewController = root;
	[self.window makeKeyAndVisible];
	return YES;
}
@end
int main(int argc, char *argv[]) { @autoreleasepool { return UIApplicationMain(argc, argv, nil, @"ShimDelegate"); } }
