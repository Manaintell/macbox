// uikit_image.m - UIImage loading and UIImageView content modes (plain UIKit source).
//
// Bundle resources (tests/make-test-pngs.py): photo.png 120x80 (left half red, right half blue),
// icon@2x.png 64x64 = 32x32 pt (green square with a transparent 4 pt border), avatar.png.
// Views (window content coordinates):
//   fill    UIViewContentModeScaleToFill     20, 20 200x40
//   fit     UIViewContentModeScaleAspectFit  240,20 130x130 (light grey background)
//   cover   UIViewContentModeScaleAspectFill 20, 80 100x100 (clips: nothing drawn past x=120)
//   center  UIViewContentModeCenter          140,80 80x80 (yellow background) with the icon
//   tinted  the icon as a template image, tint purple, 20,200 64x64
//   button  UIButtonTypeSystem with image + title "Like", 100,200 140x44
//   initWithImage: avatar at 260,200 (frame from the image size)
//   layer styling  photo 20,290 80x80 cornerRadius 40 + masksToBounds (a circle);
//                  yellow card 120,290 120x80 cornerRadius 16, 3 pt black border
// Logs "IMAGE <name> size WxH scale S" for every load and "FRAME avatar ...".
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

static UIImage *load(NSString *name)
{
	UIImage *i = [UIImage imageNamed:name];
	if (i) say(@"IMAGE %@ size %.0fx%.0f scale %.0f", name, i.size.width, i.size.height, i.scale);
	else say(@"IMAGE %@ nil", name);
	return i;
}

@interface ImageVC : UIViewController
@end
@implementation ImageVC
- (UIImageView *)iv:(UIImage *)img frame:(CGRect)f mode:(UIViewContentMode)m bg:(UIColor *)bg
{
	UIImageView *v = [[UIImageView alloc] initWithFrame:f];
	v.image = img;
	v.contentMode = m;
	v.backgroundColor = bg;
	[self.view addSubview:v];
	return v;
}
- (void)viewDidLoad
{
	[super viewDidLoad];
	self.view.backgroundColor = [UIColor whiteColor];
	UIImage *photo = load(@"photo"), *icon = load(@"icon"), *avatar = load(@"avatar.png");
	load(@"does-not-exist");
	UIImage *fromFile = [UIImage imageWithContentsOfFile:[[NSBundle mainBundle] pathForResource:@"photo" ofType:@"png"]];
	say(@"IMAGE contentsOfFile size %.0fx%.0f", fromFile.size.width, fromFile.size.height);
	NSData *png = UIImagePNGRepresentation([UIImage imageWithCGImage:photo.CGImage]);
	say(@"IMAGE data roundtrip %@", [UIImage imageWithData:[NSData dataWithContentsOfFile:[[NSBundle mainBundle] pathForResource:@"photo" ofType:@"png"]]] ? @"ok" : @"nil");
	(void)png;
	[self iv:photo frame:CGRectMake(20, 20, 200, 40) mode:UIViewContentModeScaleToFill bg:nil];
	[self iv:photo frame:CGRectMake(240, 20, 130, 130) mode:UIViewContentModeScaleAspectFit bg:[UIColor colorWithWhite:0.85 alpha:1]];
	[self iv:photo frame:CGRectMake(20, 80, 100, 100) mode:UIViewContentModeScaleAspectFill bg:nil];
	[self iv:icon frame:CGRectMake(140, 80, 80, 80) mode:UIViewContentModeCenter bg:[UIColor yellowColor]];
	UIImageView *tinted = [self iv:[icon imageWithRenderingMode:UIImageRenderingModeAlwaysTemplate] frame:CGRectMake(20, 200, 64, 64) mode:UIViewContentModeScaleToFill bg:nil];
	tinted.tintColor = [UIColor purpleColor];
	UIButton *b = [UIButton buttonWithType:UIButtonTypeSystem];
	[b setImage:icon forState:UIControlStateNormal];
	[b setTitle:@"Like" forState:UIControlStateNormal];
	b.frame = CGRectMake(100, 200, 140, 44);
	[self.view addSubview:b];
	UIImageView *av = [[UIImageView alloc] initWithImage:avatar];
	av.frame = CGRectOffset(av.frame, 260, 200);
	[self.view addSubview:av];
	// CALayer styling through view.layer: a circular photo and a bordered rounded card
	UIImageView *round = [self iv:photo frame:CGRectMake(20, 290, 80, 80) mode:UIViewContentModeScaleAspectFill bg:nil];
	round.layer.cornerRadius = 40;
	round.layer.masksToBounds = YES;
	UIView *card = [[UIView alloc] initWithFrame:CGRectMake(120, 290, 120, 80)];
	card.backgroundColor = [UIColor yellowColor];
	card.layer.cornerRadius = 16;
	card.layer.borderWidth = 3;
	card.layer.borderColor = [UIColor blackColor].CGColor;
	[self.view addSubview:card];
	say(@"LAYER corner %.0f masks %d border %.0f", round.layer.cornerRadius, round.layer.masksToBounds, card.layer.borderWidth);
	say(@"FRAME avatar %.0f %.0f %.0f %.0f", av.frame.origin.x, av.frame.origin.y, av.frame.size.width, av.frame.size.height);
	say(@"INTRINSIC icon view %.0fx%.0f", [[[UIImageView alloc] initWithImage:icon] intrinsicContentSize].width, [[[UIImageView alloc] initWithImage:icon] intrinsicContentSize].height);
}
@end

@interface AppDelegate : UIResponder <UIApplicationDelegate>
@property (nonatomic, strong) UIWindow *window;
@end
@implementation AppDelegate
- (BOOL)application:(UIApplication *)app didFinishLaunchingWithOptions:(NSDictionary *)opts
{
	self.window = [[UIWindow alloc] initWithFrame:[[UIScreen mainScreen] bounds]];
	self.window.rootViewController = [ImageVC new];
	[self.window makeKeyAndVisible];
	say(@"READY");
	return YES;
}
@end

int main(int argc, char *argv[])
{
	@autoreleasepool { return UIApplicationMain(argc, argv, nil, @"AppDelegate"); }
}
