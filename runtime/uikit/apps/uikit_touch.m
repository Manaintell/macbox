// uikit_touch.m - exercises the macbox UIKit touch pipeline with plain UIKit source (no AppKit).
//
// Layout (points, window content coordinates, origin top-left), window 390 x 720:
//   status label         y   8..40
//   TouchPad (custom UIView overriding touchesBegan/Moved/Ended; draws the trail)  20,50 350x170
//   "Drag me" UIButton   95,240 200x60, logs every UIControlEvent it receives
//   plain UIView         20,320 350x40 (no touch overrides -> forwarded to the view controller)
//   UIScrollView         20,380 350x320, 30 rows of 50 pt (contentSize 350x1500), delegate logs
//                        offsets; row 1 holds a UIButton "Row button" (canCancelContentTouches)
// Every event is printed as one machine-readable line on stdout (see tests/touch-e2e.sh).
#import <UIKit/UIKit.h>
#include <objc/runtime.h>
#include <stdio.h>
#include <stdlib.h>

static void say(NSString *fmt, ...) NS_FORMAT_FUNCTION(1, 2);
static void say(NSString *fmt, ...)
{
	va_list ap; va_start(ap, fmt);
	NSString *s = [[NSString alloc] initWithFormat:fmt arguments:ap];
	va_end(ap);
	printf("%s\n", [s UTF8String]);
}

static const char *phaseName(UITouchPhase p)
{
	switch (p) { case UITouchPhaseBegan: return "began"; case UITouchPhaseMoved: return "moved";
	case UITouchPhaseEnded: return "ended"; case UITouchPhaseCancelled: return "cancelled"; default: return "other"; }
}

@interface TouchPad : UIView
@property (nonatomic, strong) NSMutableArray<NSValue *> *trail;
@property (nonatomic) int moves;
@end
@implementation TouchPad
- (void)log:(NSSet *)touches
{
	UITouch *t = [touches anyObject];
	CGPoint p = [t locationInView:self], w = [t locationInView:nil];
	say(@"PAD %s %.0f %.0f win %.0f %.0f taps %lu", phaseName(t.phase), p.x, p.y, w.x, w.y, (unsigned long)t.tapCount);
	[self.trail addObject:[NSValue valueWithBytes:&p objCType:@encode(CGPoint)]];
	[self setNeedsDisplay:YES];
}
- (void)touchesBegan:(NSSet *)touches withEvent:(UIEvent *)event { self.trail = [NSMutableArray array]; self.moves = 0; [self log:touches]; }
- (void)touchesMoved:(NSSet *)touches withEvent:(UIEvent *)event { self.moves++; [self log:touches]; }
- (void)touchesEnded:(NSSet *)touches withEvent:(UIEvent *)event { [self log:touches]; say(@"PAD summary moves %d", self.moves); }
- (void)touchesCancelled:(NSSet *)touches withEvent:(UIEvent *)event { [self log:touches]; }
- (void)drawRect:(CGRect)rect
{
	CGContextRef c = UIGraphicsGetCurrentContext();
	CGContextSetRGBFillColor(c, 0.88, 0.92, 1.0, 1);
	CGContextFillRect(c, [self bounds]);
	if (self.trail.count < 1) return;
	CGContextSetRGBStrokeColor(c, 0.9, 0.1, 0.1, 1);
	CGContextSetLineWidth(c, 6);
	CGPoint p; [self.trail[0] getValue:&p];
	CGContextMoveToPoint(c, p.x, p.y);
	for (NSValue *v in self.trail) { [v getValue:&p]; CGContextAddLineToPoint(c, p.x, p.y); }
	CGContextStrokePath(c);
	CGContextSetRGBFillColor(c, 0.1, 0.6, 0.1, 1);
	CGContextFillRect(c, CGRectMake(p.x - 7, p.y - 7, 14, 14));
}
@end

@interface TouchVC : UIViewController <UIScrollViewDelegate>
@property (nonatomic, strong) UILabel *status;
@end
@implementation TouchVC
- (void)touchesBegan:(NSSet *)touches withEvent:(UIEvent *)event
{
	UITouch *t = [touches anyObject];
	say(@"VC touchesBegan from %s at %.0f %.0f", object_getClassName(t.view), [t locationInView:self.view].x, [t locationInView:self.view].y);
}
- (void)touchesEnded:(NSSet *)touches withEvent:(UIEvent *)event { say(@"VC touchesEnded"); }
- (void)scrollViewWillBeginDragging:(UIScrollView *)sv { say(@"SCROLL willBeginDragging"); }
- (void)scrollViewDidScroll:(UIScrollView *)sv
{
	self.status.text = [NSString stringWithFormat:@"offset %.0f", sv.contentOffset.y];
}
- (void)scrollViewDidEndDragging:(UIScrollView *)sv willDecelerate:(BOOL)d { say(@"SCROLL endDragging offset %.0f %.0f", sv.contentOffset.x, sv.contentOffset.y); }
@end

@interface AppDelegate : UIResponder <UIApplicationDelegate>
@property (nonatomic, strong) UIWindow *window;
@property (nonatomic, strong) TouchVC *vc;
@property (nonatomic, strong) UIScrollView *scroll;
@end

@implementation AppDelegate
- (void)event:(UIControl *)c forEvent:(UIControlEvents)e name:(const char *)n { say(@"BUTTON %s %s", [[(UIButton *)c titleForState:UIControlStateNormal] UTF8String], n); }
#define EV(sel, ev) - (void)sel:(UIControl *)c { [self event:c forEvent:ev name:#ev]; }
EV(down, UIControlEventTouchDown)
EV(downRepeat, UIControlEventTouchDownRepeat)
EV(dragIn, UIControlEventTouchDragInside)
EV(dragOut, UIControlEventTouchDragOutside)
EV(dragEnter, UIControlEventTouchDragEnter)
EV(dragExit, UIControlEventTouchDragExit)
EV(upIn, UIControlEventTouchUpInside)
EV(upOut, UIControlEventTouchUpOutside)
EV(cancel, UIControlEventTouchCancel)
EV(primary, UIControlEventPrimaryActionTriggered)

- (void)wire:(UIButton *)b
{
	struct { SEL s; UIControlEvents e; } m[] = {
		{@selector(down:), UIControlEventTouchDown}, {@selector(downRepeat:), UIControlEventTouchDownRepeat},
		{@selector(dragIn:), UIControlEventTouchDragInside}, {@selector(dragOut:), UIControlEventTouchDragOutside},
		{@selector(dragEnter:), UIControlEventTouchDragEnter}, {@selector(dragExit:), UIControlEventTouchDragExit},
		{@selector(upIn:), UIControlEventTouchUpInside}, {@selector(upOut:), UIControlEventTouchUpOutside},
		{@selector(cancel:), UIControlEventTouchCancel}, {@selector(primary:), UIControlEventPrimaryActionTriggered}};
	for (unsigned i = 0; i < sizeof m / sizeof m[0]; i++) [b addTarget:self action:m[i].s forControlEvents:m[i].e];
}

- (BOOL)application:(UIApplication *)app didFinishLaunchingWithOptions:(NSDictionary *)opts
{
	UIWindow *window = [[UIWindow alloc] initWithFrame:CGRectMake(0, 0, 390, 720)];
	window.backgroundColor = [UIColor whiteColor];
	TouchVC *vc = [[TouchVC alloc] init];
	UIView *root = vc.view;

	UILabel *status = [[UILabel alloc] initWithFrame:CGRectMake(20, 8, 350, 32)];
	status.text = @"offset 0";
	status.font = [UIFont systemFontOfSize:20];
	[root addSubview:status];
	vc.status = status;

	TouchPad *pad = [[TouchPad alloc] initWithFrame:CGRectMake(20, 50, 350, 170)];
	[root addSubview:pad];

	UIButton *b = [UIButton buttonWithType:UIButtonTypeCustom];
	b.frame = CGRectMake(95, 240, 200, 60);
	b.backgroundColor = [UIColor blueColor];
	[b setTitle:@"Drag me" forState:UIControlStateNormal];
	[self wire:b];
	[root addSubview:b];

	UIView *plain = [[UIView alloc] initWithFrame:CGRectMake(20, 320, 350, 40)];
	plain.backgroundColor = [UIColor colorWithRed:1 green:0.85 blue:0.4 alpha:1];
	[root addSubview:plain];

	UIScrollView *sv = [[UIScrollView alloc] initWithFrame:CGRectMake(20, 380, 350, 320)];
	sv.backgroundColor = [UIColor colorWithRed:0.95 green:0.95 blue:0.95 alpha:1];
	sv.contentSize = CGSizeMake(350, 1500);
	sv.delegate = vc;
	for (int i = 0; i < 30; i++) {
		UIView *row = [[UIView alloc] initWithFrame:CGRectMake(0, i * 50, 350, 50)];
		row.backgroundColor = (i % 2) ? [UIColor colorWithRed:0.8 green:0.9 blue:0.8 alpha:1] : [UIColor colorWithRed:0.9 green:0.8 blue:0.9 alpha:1];
		UILabel *l = [[UILabel alloc] initWithFrame:CGRectMake(12, 10, 200, 30)];
		l.text = [NSString stringWithFormat:@"Row %d", i];
		l.font = [UIFont systemFontOfSize:20];
		[row addSubview:l];
		if (i == 1) {
			UIButton *rb = [UIButton buttonWithType:UIButtonTypeCustom];
			rb.frame = CGRectMake(220, 5, 120, 40);
			rb.backgroundColor = [UIColor redColor];
			[rb setTitle:@"Row button" forState:UIControlStateNormal];
			[self wire:rb];
			[row addSubview:rb];
		}
		[sv addSubview:row];
	}
	[root addSubview:sv];
	self.scroll = sv;

	window.rootViewController = vc;
	self.window = window;
	self.vc = vc;
	[window makeKeyAndVisible];
	say(@"LAUNCHED uikit_touch window 390x720");
	[NSTimer scheduledTimerWithTimeInterval:600 target:self selector:@selector(finish:) userInfo:nil repeats:NO];
	return YES;
}
- (void)finish:(NSTimer *)t { exit(0); }
@end

int main(int argc, char *argv[])
{
	setbuf(stdout, NULL);
	return UIApplicationMain(argc, argv, nil, @"AppDelegate");
}
