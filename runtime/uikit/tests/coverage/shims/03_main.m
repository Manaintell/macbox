// main + app delegate shim for samples/03_gallery.m: the gallery in a navigation controller.
#import <UIKit/UIKit.h>
@interface GalleryViewController : UICollectionViewController
@end
@interface ShimDelegate : UIResponder <UIApplicationDelegate>
@property (nonatomic, strong) UIWindow *window;
@end
@implementation ShimDelegate
- (BOOL)application:(UIApplication *)app didFinishLaunchingWithOptions:(NSDictionary *)o
{
	self.window = [[UIWindow alloc] initWithFrame:[UIScreen mainScreen].bounds];
	GalleryViewController *g = [[GalleryViewController alloc] init];
	g.title = @"Gallery";
	self.window.rootViewController = [[UINavigationController alloc] initWithRootViewController:g];
	[self.window makeKeyAndVisible];
	return YES;
}
@end
int main(int argc, char *argv[]) { @autoreleasepool { return UIApplicationMain(argc, argv, nil, @"ShimDelegate"); } }
