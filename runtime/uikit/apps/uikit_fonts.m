// uikit_fonts.m - shows what the UIKit system font resolves to (before/after the font fallback).
#import <UIKit/UIKit.h>
#include <stdio.h>
#include <stdlib.h>

@interface FontDelegate : UIResponder <UIApplicationDelegate>
@property (nonatomic, strong) UIWindow *window;
@end
@implementation FontDelegate
- (UILabel *)label:(NSString *)text font:(UIFont *)font y:(CGFloat)y in:(UIView *)v
{
	UILabel *l = [[UILabel alloc] initWithFrame:CGRectMake(16, y, 500, font.pointSize * 1.5)];
	l.text = text; l.font = font; l.textColor = [UIColor blackColor];
	[v addSubview:l];
	// -nsFont is Darling UIKit's private bridge to the AppKit font that actually draws.
	id ns = [font respondsToSelector:@selector(nsFont)] ? [font performSelector:@selector(nsFont)] : nil;
	printf("FONT %-30s -> UIFont %s %.0f | NSFont %s / %s\n", [text UTF8String], [[font fontName] UTF8String], font.pointSize,
	       [[ns valueForKey:@"fontName"] UTF8String] ?: "-", [[ns valueForKey:@"displayName"] UTF8String] ?: "-");
	return l;
}
- (BOOL)application:(UIApplication *)app didFinishLaunchingWithOptions:(NSDictionary *)opts
{
	UIWindow *w = [[UIWindow alloc] initWithFrame:CGRectMake(0, 0, 540, 420)];
	w.backgroundColor = [UIColor whiteColor];
	UIViewController *vc = [[UIViewController alloc] init];
	UIView *v = vc.view;
	[self label:@"systemFont 17: Settings" font:[UIFont systemFontOfSize:17] y:16 in:v];
	[self label:@"boldSystemFont 17: Settings" font:[UIFont boldSystemFontOfSize:17] y:50 in:v];
	[self label:@"systemFont 28: Hello, iPhone" font:[UIFont systemFontOfSize:28] y:90 in:v];
	[self label:@"bold 28: Hello, iPhone" font:[UIFont boldSystemFontOfSize:28] y:140 in:v];
	[self label:@"system 13: 0123456789 Wiggly" font:[UIFont systemFontOfSize:13] y:200 in:v];
	UIButton *b = [UIButton buttonWithType:UIButtonTypeCustom];
	b.frame = CGRectMake(16, 240, 240, 60); b.backgroundColor = [UIColor blueColor];
	[b setTitle:@"Bold button title" forState:UIControlStateNormal];
	[v addSubview:b];
	w.rootViewController = vc; self.window = w; [w makeKeyAndVisible];
	printf("FONTS shown\n");
	return YES;
}
@end
int main(int argc, char *argv[]) { setbuf(stdout, NULL); return UIApplicationMain(argc, argv, nil, @"FontDelegate"); }
