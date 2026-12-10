// uikit_gestures.m - gesture recognizer test app (plain UIKit source).
//
// Areas (window content coordinates):
//   tap box     20, 20 170x120  single tap (requires the double tap to fail) and double tap
//   long box   200, 20 170x120  UILongPressGestureRecognizer (0.5 s)
//   pan area    20,160 350x200  a 60x60 square (starts at 40,180) dragged by a pan recognizer
//   swipe area  20,380 350x120  left and right UISwipeGestureRecognizers
//   container   20,520 350x100  tap recognizer on the container; a UIButton inside at 40,540 120x50
// Logs: "TAP single|double", "LONG began|ended", "PAN began|ended center x y translation dx dy",
// "SWIPE left|right", "TAP container", "BUTTON tapped", "TOUCHES <view> began|cancelled|ended".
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

// Logs the touches a view still receives next to its recognizers.
@interface TouchLogView : UIView
@property (nonatomic, copy) NSString *name;
@end
@implementation TouchLogView
- (void)touchesBegan:(NSSet *)t withEvent:(UIEvent *)e { say(@"TOUCHES %@ began", self.name); }
- (void)touchesEnded:(NSSet *)t withEvent:(UIEvent *)e { say(@"TOUCHES %@ ended", self.name); }
- (void)touchesCancelled:(NSSet *)t withEvent:(UIEvent *)e { say(@"TOUCHES %@ cancelled", self.name); }
@end

@interface GestureVC : UIViewController
@property (nonatomic, strong) UIView *square;
@property (nonatomic, strong) UILabel *status;
@end

@implementation GestureVC
- (TouchLogView *)box:(CGRect)f color:(UIColor *)c name:(NSString *)n
{
	TouchLogView *v = [[TouchLogView alloc] initWithFrame:f];
	v.backgroundColor = c;
	v.name = n;
	UILabel *l = [[UILabel alloc] initWithFrame:CGRectMake(8, 4, f.size.width - 16, 24)];
	l.text = n;
	l.font = [UIFont boldSystemFontOfSize:15];
	[v addSubview:l];
	[self.view addSubview:v];
	return v;
}
- (void)viewDidLoad
{
	[super viewDidLoad];
	self.view.backgroundColor = [UIColor whiteColor];
	UIView *tapBox = [self box:CGRectMake(20, 20, 170, 120) color:[UIColor colorWithRed:0.85 green:0.9 blue:1 alpha:1] name:@"tap"];
	UITapGestureRecognizer *dbl = [[UITapGestureRecognizer alloc] initWithTarget:self action:@selector(doubleTap:)];
	dbl.numberOfTapsRequired = 2;
	UITapGestureRecognizer *single = [[UITapGestureRecognizer alloc] initWithTarget:self action:@selector(singleTap:)];
	[single requireGestureRecognizerToFail:dbl];
	[tapBox addGestureRecognizer:single];
	[tapBox addGestureRecognizer:dbl];

	UIView *longBox = [self box:CGRectMake(200, 20, 170, 120) color:[UIColor colorWithRed:1 green:0.9 blue:0.85 alpha:1] name:@"long"];
	[longBox addGestureRecognizer:[[UILongPressGestureRecognizer alloc] initWithTarget:self action:@selector(longPress:)]];

	[self box:CGRectMake(20, 160, 350, 200) color:[UIColor colorWithWhite:0.95 alpha:1] name:@"pan area"];
	self.square = [[UIView alloc] initWithFrame:CGRectMake(40, 180, 60, 60)];
	self.square.backgroundColor = [UIColor systemGreenColor];
	[self.square addGestureRecognizer:[[UIPanGestureRecognizer alloc] initWithTarget:self action:@selector(pan:)]];
	[self.view addSubview:self.square];

	TouchLogView *swipe = [self box:CGRectMake(20, 380, 350, 120) color:[UIColor colorWithRed:0.9 green:1 blue:0.9 alpha:1] name:@"swipe"];
	UISwipeGestureRecognizer *l = [[UISwipeGestureRecognizer alloc] initWithTarget:self action:@selector(swipe:)];
	l.direction = UISwipeGestureRecognizerDirectionLeft;
	UISwipeGestureRecognizer *r = [[UISwipeGestureRecognizer alloc] initWithTarget:self action:@selector(swipe:)];
	r.direction = UISwipeGestureRecognizerDirectionRight;
	[swipe addGestureRecognizer:l];
	[swipe addGestureRecognizer:r];

	UIView *container = [self box:CGRectMake(20, 520, 350, 100) color:[UIColor colorWithWhite:0.9 alpha:1] name:@"container"];
	[container addGestureRecognizer:[[UITapGestureRecognizer alloc] initWithTarget:self action:@selector(containerTap:)]];
	UIButton *b = [UIButton buttonWithType:UIButtonTypeSystem];
	[b setTitle:@"Button" forState:UIControlStateNormal];
	b.backgroundColor = [UIColor whiteColor];
	b.frame = CGRectMake(20, 20, 120, 50);
	[b addTarget:self action:@selector(button:) forControlEvents:UIControlEventTouchUpInside];
	[container addSubview:b];

	self.status = [[UILabel alloc] initWithFrame:CGRectMake(20, 640, 350, 30)];
	self.status.text = @"ready";
	[self.view addSubview:self.status];
}
- (void)show:(NSString *)s { self.status.text = s; say(@"%@", s); }
- (void)singleTap:(UITapGestureRecognizer *)g { CGPoint p = [g locationInView:g.view]; [self show:[NSString stringWithFormat:@"TAP single at %.0f %.0f", p.x, p.y]]; }
- (void)doubleTap:(UITapGestureRecognizer *)g { [self show:@"TAP double"]; }
- (void)longPress:(UILongPressGestureRecognizer *)g
{
	if (g.state == UIGestureRecognizerStateBegan) [self show:@"LONG began"];
	else if (g.state == UIGestureRecognizerStateEnded) [self show:@"LONG ended"];
}
- (void)pan:(UIPanGestureRecognizer *)g
{
	CGPoint t = [g translationInView:self.view];
	if (g.state == UIGestureRecognizerStateBegan) say(@"PAN began translation %.0f %.0f", t.x, t.y);
	if (g.state == UIGestureRecognizerStateBegan || g.state == UIGestureRecognizerStateChanged) {
		CGPoint c = self.square.center;
		self.square.center = CGPointMake(c.x + t.x, c.y + t.y);
		[g setTranslation:CGPointZero inView:self.view];
	}
	if (g.state == UIGestureRecognizerStateEnded)
		[self show:[NSString stringWithFormat:@"PAN ended center %.0f %.0f", self.square.center.x, self.square.center.y]];
}
- (void)swipe:(UISwipeGestureRecognizer *)g { [self show:g.direction == UISwipeGestureRecognizerDirectionLeft ? @"SWIPE left" : @"SWIPE right"]; }
- (void)containerTap:(UITapGestureRecognizer *)g { [self show:@"TAP container"]; }
- (void)button:(id)s { [self show:@"BUTTON tapped"]; }
@end

@interface AppDelegate : UIResponder <UIApplicationDelegate>
@property (nonatomic, strong) UIWindow *window;
@end
@implementation AppDelegate
- (BOOL)application:(UIApplication *)app didFinishLaunchingWithOptions:(NSDictionary *)opts
{
	self.window = [[UIWindow alloc] initWithFrame:[[UIScreen mainScreen] bounds]];
	self.window.rootViewController = [GestureVC new];
	[self.window makeKeyAndVisible];
	say(@"READY");
	return YES;
}
@end

int main(int argc, char *argv[])
{
	@autoreleasepool { return UIApplicationMain(argc, argv, nil, @"AppDelegate"); }
}
