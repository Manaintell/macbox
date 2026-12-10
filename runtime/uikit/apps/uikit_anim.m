// uikit_anim.m - UIView animation test app (plain UIKit source).
//
// Buttons (a row at y 60) start the scenarios; each logs "ANIM <scenario> ..." lines with
// milliseconds since the scenario began ("t=<ms>"). Sampling reads the on-screen (presentation)
// frame through NSView's own -frame, which on this runtime is what is drawn; -[UIView frame] is
// the model value, as on iOS. Scenarios:
//   move    box x 20 -> 220 in 2.0 s (ease-in-out), sampled every ~1/60 s; model read at once
//   order   three animations of 0.6, 0.3 and 0.9 s, the 0.3 one chaining a 0.2 s one; a 0.3 s
//           one after a 0.3 s delay; completion order and times
//   spring  0.8 s spring (damping 0.5) x 20 -> 220: overshoot
//   fade    alpha 1 -> 0.2 and background red -> blue over 2 s (screenshot halfway)
//   interrupt  move to x 300 in 1.0 s, at 0.3 s move to x 100 in 0.4 s (additive): both
//           completions with finished=1, second first; ends at 100
//   layout  a height constraint 40 -> 140 inside an animation block with layoutIfNeeded
//   link    a CADisplayLink for 1 s: frame count and mean interval
//   push / present   animated navigation push and modal presentation, sampled
//   cross   transitionWithView crossDissolve
#import <UIKit/UIKit.h>
#import <AppKit/NSView.h>
#include <stdio.h>
#include <time.h>

// (CLOCK_MONOTONIC under Darling occasionally reads a second behind; NSDate does not)
static double now_ms(void) { return [NSDate timeIntervalSinceReferenceDate] * 1000.0; }
static void say(NSString *fmt, ...) NS_FORMAT_FUNCTION(1, 2);
static void say(NSString *fmt, ...)
{
	va_list ap; va_start(ap, fmt);
	NSString *s = [[NSString alloc] initWithFormat:fmt arguments:ap];
	va_end(ap);
	printf("%s\n", [s UTF8String]); fflush(stdout);
}
// What is on screen: NSView's frame (UIView's -frame returns the model value while animating).
static NSRect Shown(UIView *v) { IMP f = class_getMethodImplementation([NSView class], @selector(frame)); return ((NSRect (*)(id, SEL))f)(v, @selector(frame)); }

@interface Sampler : NSObject
@property (nonatomic, copy) NSString *tag;
@property (nonatomic, copy) NSString *(^probe)(void);
@property (nonatomic) double t0;
@property (nonatomic, strong) NSTimer *timer;
@property (nonatomic) int n;
@end
@implementation Sampler
+ (instancetype)tag:(NSString *)tag every:(double)s for:(double)total t0:(double)t0 probe:(NSString *(^)(void))p
{
	Sampler *x = [Sampler new];
	x.tag = tag; x.probe = p; x.t0 = t0;
	x.timer = [NSTimer timerWithTimeInterval:s target:x selector:@selector(fire:) userInfo:@(total) repeats:YES];
	[[NSRunLoop currentRunLoop] addTimer:x.timer forMode:NSRunLoopCommonModes];
	return x;
}
- (void)fire:(NSTimer *)t
{
	double el = now_ms() - self.t0;
	say(@"SAMPLE %@ t=%.0f %@", self.tag, el, self.probe());
	if (el > [t.userInfo doubleValue] * 1000) [t invalidate];
}
@end

@interface LifeVC : UIViewController
@property (nonatomic, copy) NSString *name;
@property (nonatomic) double t0;
@end
@implementation LifeVC
- (void)viewDidLoad { [super viewDidLoad]; self.view.backgroundColor = [UIColor colorWithRed:0.85 green:1 blue:0.85 alpha:1]; self.title = self.name; }
- (void)viewWillAppear:(BOOL)a { [super viewWillAppear:a]; say(@"LIFE %@ viewWillAppear animated=%d", self.name, a); }
- (void)viewDidAppear:(BOOL)a { [super viewDidAppear:a]; say(@"LIFE %@ viewDidAppear", self.name); }
- (void)viewWillDisappear:(BOOL)a { [super viewWillDisappear:a]; say(@"LIFE %@ viewWillDisappear", self.name); }
- (void)viewDidDisappear:(BOOL)a { [super viewDidDisappear:a]; say(@"LIFE %@ viewDidDisappear", self.name); }
@end

@interface AnimVC : LifeVC
@property (nonatomic, strong) UIView *box, *box2, *bar;
@property (nonatomic, strong) NSLayoutConstraint *barHeight;
@property (nonatomic, strong) UILabel *label;
@property (nonatomic, strong) NSMutableArray *keep;
@property (nonatomic, strong) CADisplayLink *link;
@property (nonatomic) int linkFrames;
@property (nonatomic) double linkStart, linkLast;
@end
@implementation AnimVC
- (void)viewDidLoad
{
	[super viewDidLoad];
	self.view.backgroundColor = [UIColor whiteColor];
	self.keep = [NSMutableArray array];
	NSArray *names = @[@"move", @"order", @"spring", @"fade", @"intr", @"layout", @"link", @"push", @"modal", @"cross"];
	for (NSUInteger i = 0; i < names.count; i++) {
		UIButton *b = [UIButton buttonWithType:UIButtonTypeSystem];
		[b setTitle:names[i] forState:UIControlStateNormal];
		b.titleLabel.font = [UIFont systemFontOfSize:12];
		b.frame = CGRectMake(4 + (i % 5) * 77, 4 + (i / 5) * 36, 73, 32);
		b.backgroundColor = [UIColor systemGray5Color];
		b.tag = i;
		[b addTarget:self action:@selector(go:) forControlEvents:UIControlEventTouchUpInside];
		[self.view addSubview:b];
	}
	self.box = [[UIView alloc] initWithFrame:CGRectMake(20, 100, 80, 80)];
	self.box.backgroundColor = [UIColor systemRedColor];
	[self.view addSubview:self.box];
	self.box2 = [[UIView alloc] initWithFrame:CGRectMake(20, 200, 80, 80)];
	self.box2.backgroundColor = [UIColor systemGreenColor];
	[self.view addSubview:self.box2];
	self.bar = [UIView new];
	self.bar.translatesAutoresizingMaskIntoConstraints = NO;
	self.bar.backgroundColor = [UIColor systemPurpleColor];
	[self.view addSubview:self.bar];
	self.barHeight = [self.bar.heightAnchor constraintEqualToConstant:40];
	[NSLayoutConstraint activateConstraints:@[[self.bar.leadingAnchor constraintEqualToAnchor:self.view.leadingAnchor constant:20],
		[self.bar.widthAnchor constraintEqualToConstant:60], [self.bar.topAnchor constraintEqualToAnchor:self.view.topAnchor constant:300], self.barHeight]];
	self.label = [[UILabel alloc] initWithFrame:CGRectMake(120, 300, 250, 40)];
	self.label.text = @"Before";
	self.label.backgroundColor = [UIColor systemYellowColor];
	[self.view addSubview:self.label];
}
- (void)viewDidAppear:(BOOL)a
{
	[super viewDidAppear:a];
	say(@"READY anim box=%@", NSStringFromCGRect(self.box.frame));
}
- (void)go:(UIButton *)b
{
	double t0 = now_ms();
	__weak AnimVC *me = self;
	UIView *box = self.box, *box2 = self.box2;
	switch (b.tag) {
	case 0: { // move
		[UIView animateWithDuration:2.0 animations:^{ box.frame = CGRectMake(220, 100, 80, 80); }
		                 completion:^(BOOL f) { say(@"ANIM move done finished=%d t=%.0f shown=%@", f, now_ms() - t0, NSStringFromRect(Shown(box))); }];
		say(@"ANIM move model=%@ shown=%@ center=%@", NSStringFromCGRect(box.frame), NSStringFromRect(Shown(box)), NSStringFromCGPoint(box.center));
		[self.keep addObject:[Sampler tag:@"move" every:1.0 / 60 for:2.1 t0:t0 probe:^NSString *{ return [NSString stringWithFormat:@"x=%.1f", Shown(box).origin.x]; }]];
		break;
	}
	case 1: { // order
		UIView *v1 = [[UIView alloc] initWithFrame:CGRectMake(300, 400, 20, 20)], *v2 = [[UIView alloc] initWithFrame:CGRectMake(300, 430, 20, 20)],
		       *v3 = [[UIView alloc] initWithFrame:CGRectMake(300, 460, 20, 20)], *v4 = [[UIView alloc] initWithFrame:CGRectMake(300, 490, 20, 20)];
		for (UIView *v in @[v1, v2, v3, v4]) { v.backgroundColor = [UIColor blackColor]; [self.view addSubview:v]; }
		[UIView animateWithDuration:0.6 animations:^{ v1.frame = CGRectOffset(v1.frame, -100, 0); } completion:^(BOOL f) { say(@"ANIM order B(0.6) t=%.0f", now_ms() - t0); }];
		[UIView animateWithDuration:0.3 animations:^{ v2.frame = CGRectOffset(v2.frame, -100, 0); } completion:^(BOOL f) {
			say(@"ANIM order C(0.3) t=%.0f", now_ms() - t0);
			[UIView animateWithDuration:0.2 animations:^{ v2.alpha = 0.5; } completion:^(BOOL f2) { say(@"ANIM order E(C+0.2) t=%.0f", now_ms() - t0); }];
		}];
		[UIView animateWithDuration:0.9 animations:^{ v3.frame = CGRectOffset(v3.frame, -100, 0); } completion:^(BOOL f) { say(@"ANIM order D(0.9) t=%.0f", now_ms() - t0); }];
		[UIView animateWithDuration:0.3 delay:0.3 options:0 animations:^{ v4.frame = CGRectOffset(v4.frame, -100, 0); } completion:^(BOOL f) { say(@"ANIM order F(delay0.3+0.3) t=%.0f", now_ms() - t0); }];
		[UIView animateWithDuration:0.4 animations:^{} completion:^(BOOL f) { say(@"ANIM order G(nothing) t=%.0f finished=%d", now_ms() - t0, f); }];
		[self.keep addObject:[Sampler tag:@"orderF" every:0.1 for:0.7 t0:t0 probe:^NSString *{ return [NSString stringWithFormat:@"x=%.1f", Shown(v4).origin.x]; }]];
		break;
	}
	case 2: { // spring
		box2.frame = CGRectMake(20, 200, 80, 80);
		[UIView animateWithDuration:0.8 delay:0 usingSpringWithDamping:0.5 initialSpringVelocity:0 options:0 animations:^{ box2.frame = CGRectMake(220, 200, 80, 80); }
		                 completion:^(BOOL f) { say(@"ANIM spring done t=%.0f shown=%@", now_ms() - t0, NSStringFromRect(Shown(box2))); }];
		[self.keep addObject:[Sampler tag:@"spring" every:1.0 / 60 for:0.9 t0:t0 probe:^NSString *{ return [NSString stringWithFormat:@"x=%.1f", Shown(box2).origin.x]; }]];
		break;
	}
	case 3: { // fade
		[UIView animateWithDuration:2.0 delay:0 options:UIViewAnimationOptionCurveLinear animations:^{ box.alpha = 0.2; box.backgroundColor = [UIColor systemBlueColor]; }
		                 completion:^(BOOL f) { say(@"ANIM fade done t=%.0f alpha=%.2f", now_ms() - t0, box.alpha); }];
		say(@"ANIM fade model alpha=%.2f shownAlpha=%.2f", box.alpha, [box alphaValue]);
		[self.keep addObject:[Sampler tag:@"fade" every:0.25 for:2.1 t0:t0 probe:^NSString *{ return [NSString stringWithFormat:@"alpha=%.2f", [box alphaValue]]; }]];
		break;
	}
	case 4: { // interrupt (additive)
		box2.frame = CGRectMake(20, 200, 80, 80);
		[UIView animateWithDuration:1.0 delay:0 options:UIViewAnimationOptionCurveLinear animations:^{ box2.frame = CGRectMake(300, 200, 80, 80); }
		                 completion:^(BOOL f) { say(@"ANIM intr first done finished=%d t=%.0f shown=%@", f, now_ms() - t0, NSStringFromRect(Shown(box2))); }];
		[NSTimer scheduledTimerWithTimeInterval:0.3 repeats:NO block:^(NSTimer *tm) {
			say(@"ANIM intr second starts at shown x=%.1f", Shown(box2).origin.x);
			[UIView animateWithDuration:0.4 delay:0 options:UIViewAnimationOptionCurveLinear animations:^{ box2.frame = CGRectMake(100, 200, 80, 80); }
			                 completion:^(BOOL f) { say(@"ANIM intr second done finished=%d t=%.0f model=%@", f, now_ms() - t0, NSStringFromCGRect(box2.frame)); }];
			say(@"ANIM intr after second shown x=%.1f model x=%.0f", Shown(box2).origin.x, box2.frame.origin.x);
		}];
		[self.keep addObject:[Sampler tag:@"intr" every:0.05 for:1.1 t0:t0 probe:^NSString *{ return [NSString stringWithFormat:@"x=%.1f", Shown(box2).origin.x]; }]];
		break;
	}
	case 5: { // layout
		UIView *bar = self.bar;
		[UIView animateWithDuration:0.5 animations:^{ me.barHeight.constant = 140; [me.view layoutIfNeeded]; }
		                 completion:^(BOOL f) { say(@"ANIM layout done t=%.0f model=%@ shown=%@", now_ms() - t0, NSStringFromCGRect(bar.frame), NSStringFromRect(Shown(bar))); }];
		say(@"ANIM layout model=%@ shown=%@", NSStringFromCGRect(bar.frame), NSStringFromRect(Shown(bar)));
		[self.keep addObject:[Sampler tag:@"layout" every:0.1 for:0.6 t0:t0 probe:^NSString *{ return [NSString stringWithFormat:@"h=%.1f", Shown(bar).size.height]; }]];
		break;
	}
	case 6: { // CADisplayLink
		self.linkFrames = 0; self.linkStart = 0;
		self.link = [CADisplayLink displayLinkWithTarget:self selector:@selector(tick:)];
		[self.link addToRunLoop:[NSRunLoop mainRunLoop] forMode:NSRunLoopCommonModes];
		[NSTimer scheduledTimerWithTimeInterval:1.0 repeats:NO block:^(NSTimer *tm) {
			[me.link invalidate];
			say(@"ANIM link frames=%d mean_ms=%.1f", me.linkFrames, me.linkFrames > 1 ? (me.linkLast - me.linkStart) * 1000 / (me.linkFrames - 1) : 0);
		}];
		break;
	}
	case 7: { // push
		LifeVC *d = [LifeVC new]; d.name = @"Pushed";
		[self.navigationController pushViewController:d animated:YES];
		say(@"ANIM push called t=%.0f", now_ms() - t0);
		UIView *dv = d.view;
		[self.keep addObject:[Sampler tag:@"push" every:0.05 for:0.5 t0:t0 probe:^NSString *{ return [NSString stringWithFormat:@"x=%.1f", Shown(dv).origin.x]; }]];
		break;
	}
	case 8: { // modal
		LifeVC *m = [LifeVC new]; m.name = @"Modal";
		UINavigationController *nav = [[UINavigationController alloc] initWithRootViewController:m];
		m.navigationItem.rightBarButtonItem = [[UIBarButtonItem alloc] initWithBarButtonSystemItem:UIBarButtonSystemItemDone target:self action:@selector(dismissModal:)];
		[self presentViewController:nav animated:YES completion:^{ say(@"ANIM modal presented t=%.0f", now_ms() - t0); }];
		UIView *nv = nav.view;
		[self.keep addObject:[Sampler tag:@"modal" every:0.05 for:0.55 t0:t0 probe:^NSString *{ return [NSString stringWithFormat:@"y=%.1f", Shown(nv).origin.y]; }]];
		break;
	}
	case 9: { // cross dissolve
		UILabel *l = self.label;
		[UIView transitionWithView:l duration:0.4 options:UIViewAnimationOptionTransitionCrossDissolve animations:^{ l.text = @"After"; }
		                completion:^(BOOL f) { say(@"ANIM cross done t=%.0f text=%@ alpha=%.2f", now_ms() - t0, l.text, [l alphaValue]); }];
		[self.keep addObject:[Sampler tag:@"cross" every:0.1 for:0.45 t0:t0 probe:^NSString *{ return [NSString stringWithFormat:@"alpha=%.2f", [l alphaValue]]; }]];
		break;
	}
	}
}
- (void)dismissModal:(id)s
{
	double t0 = now_ms();
	[self dismissViewControllerAnimated:YES completion:^{ say(@"ANIM modal dismissed t=%.0f", now_ms() - t0); }];
}
- (void)tick:(CADisplayLink *)l
{
	if (self.linkFrames == 0) self.linkStart = l.timestamp;
	self.linkLast = l.timestamp;
	self.linkFrames++;
}
@end

@interface AppDelegate : UIResponder <UIApplicationDelegate>
@property (nonatomic, strong) UIWindow *window;
@end
@implementation AppDelegate
- (BOOL)application:(UIApplication *)app didFinishLaunchingWithOptions:(NSDictionary *)o
{
	AnimVC *root = [AnimVC new]; root.name = @"Anim";
	self.window = [[UIWindow alloc] initWithFrame:[UIScreen mainScreen].bounds];
	self.window.rootViewController = [[UINavigationController alloc] initWithRootViewController:root];
	[self.window makeKeyAndVisible];
	return YES;
}
@end

int main(int argc, char *argv[]) { @autoreleasepool { return UIApplicationMain(argc, argv, nil, @"AppDelegate"); } }
