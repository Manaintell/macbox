// uikit_tap.m - the smallest interactive iOS-shaped app: UIApplicationMain + app delegate +
// UIWindow + UIViewController + UILabel + UIButton with a target-action. Pure UIKit/Foundation
// source (no AppKit import), built on Linux with clang-18 + ld64.lld against Darling's UIKit.
#import <UIKit/UIKit.h>
#include <objc/runtime.h>
#include <stdio.h>
#include <stdlib.h>

@interface TapDelegate : UIResponder <UIApplicationDelegate>
@property (nonatomic, strong) UIWindow *window;
@property (nonatomic, strong) UILabel *label;
@property (nonatomic) int taps;
@end

@implementation TapDelegate
- (BOOL)application:(UIApplication *)app didFinishLaunchingWithOptions:(NSDictionary *)opts
{
	UIWindow *window = [[UIWindow alloc] initWithFrame:CGRectMake(0, 0, 390, 600)];
	window.backgroundColor = [UIColor whiteColor];
	UIViewController *vc = [[UIViewController alloc] init];

	UILabel *label = [[UILabel alloc] initWithFrame:CGRectMake(30, 40, 330, 48)];
	label.text = @"Hello from UIKit";
	label.font = [UIFont boldSystemFontOfSize:28];
	label.textColor = [UIColor redColor];
	[vc.view addSubview:label];

	UIButton *button = [UIButton buttonWithType:UIButtonTypeCustom];
	button.frame = CGRectMake(95, 200, 200, 80);
	button.backgroundColor = [UIColor blueColor];
	[button setTitle:@"Tap me" forState:UIControlStateNormal];
	[button addTarget:self action:@selector(tapped:) forControlEvents:UIControlEventTouchUpInside];
	[vc.view addSubview:button];

	window.rootViewController = vc;
	self.window = window;
	self.label = label;
	[window makeKeyAndVisible];
	printf("uikit_tap: launched; window %.0fx%.0f, button frame %.0f,%.0f %.0fx%.0f\n",
	       window.frame.size.width, window.frame.size.height, button.frame.origin.x,
	       button.frame.origin.y, button.frame.size.width, button.frame.size.height);
	[NSTimer scheduledTimerWithTimeInterval:180 target:self selector:@selector(finish:) userInfo:nil repeats:NO];
	return YES;
}

- (void)tapped:(UIButton *)sender
{
	self.taps++;
	self.label.text = [NSString stringWithFormat:@"Taps: %d", self.taps];
	printf("uikit_tap: TAP %d received (sender %s)\n", self.taps, object_getClassName(sender));
}

- (void)finish:(NSTimer *)t { puts("uikit_tap: 180 s bound reached; exiting"); exit(0); }
@end

int main(int argc, char *argv[])
{
	setbuf(stdout, NULL);
	return UIApplicationMain(argc, argv, nil, @"TapDelegate");
}
