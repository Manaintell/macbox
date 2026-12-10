// MacboxUIKitView.m - compiled INTO UIKit.framework by runtime/uikit/build-uikit.sh.
//
// The UIKit update cycle that Darling's UIKit (0f49f030) lacks, plus UIView, UILabel, UIButton,
// UIColor, UIFont, UIScreen and UIApplication API used by typical apps. Clean-room: written from
// Apple's public UIKit documentation; upstream classes are extended by categories and, where an
// upstream method must change behaviour, by replacing its implementation in +load (MBSwizzle).
//
// Update cycle. Upstream never lays out on its own (-setNeedsLayout only sets a flag and
// -layoutIfNeeded is not recursive). Here -setNeedsLayout, frame-size changes, hidden changes and
// constraint changes schedule one coalesced pass on the next run-loop turn (default, tracking and
// modal modes). The pass, per UIWindow: solve Auto Layout constraints (MacboxUIKitLayout.m), then
// walk the tree top-down calling -layoutSubviews on every view that needs it (with the owning
// controller's -viewWillLayoutSubviews / -viewDidLayoutSubviews around it), repeat while layout
// moved frames (at most 4 rounds), then -displayIfNeeded. Touch, key and presentation code call
// MacboxUIKitUpdateNow() so the screen is current when an event handler returns.
#import "MacboxUIKitInternal.h"
#import <UIKit/UIScreen.h>
#import <AppKit/NSGraphics.h>
#import <AppKit/NSStringDrawing.h>
#import <AppKit/NSAttributedString.h>
#import <AppKit/NSScreen.h>
#import <Foundation/NSRunLoop.h>
#import "UIKitPrivate.h"

// ---------------------------------------------------------------------------------------------
BOOL MacboxUIKitTrace(const char *area)
{
	static const char *t; static int init;
	if (!init) { t = getenv("MACBOX_UIKIT_TRACE"); init = 1; }
	return t != NULL && (strstr(t, "all") != NULL || strstr(t, area) != NULL);
}

IMP MBSwizzle(Class cls, SEL sel, IMP imp)
{
	Method m = class_getInstanceMethod(cls, sel);
	if (m == NULL) { fprintf(stderr, "[macbox-uikit] cannot swizzle %s %s\n", class_getName(cls), sel_getName(sel)); return NULL; }
	IMP old = method_getImplementation(m);
	if (!class_addMethod(cls, sel, imp, method_getTypeEncoding(m))) method_setImplementation(m, imp);
	return old;
}

@implementation MBViewState
- (instancetype)init
{
	self = [super init];
	if (self) {
		hug[0] = hug[1] = 250; cr[0] = cr[1] = 750;
		layoutMargins = UIEdgeInsetsMake(8, 8, 8, 8);
	}
	return self;
}
@end

static char kViewStateKey;
MBViewState *MBStateIfAny(UIView *view) { return objc_getAssociatedObject(view, &kViewStateKey); }
MBViewState *MBState(UIView *view)
{
	MBViewState *s = objc_getAssociatedObject(view, &kViewStateKey);
	if (s == nil) { s = [MBViewState new]; objc_setAssociatedObject(view, &kViewStateKey, s, OBJC_ASSOCIATION_RETAIN_NONATOMIC); }
	return s;
}
UIViewController *MBOwnerViewController(UIView *view)
{
	MBViewState *s = MBStateIfAny(view);
	UIViewController *vc = s ? s->owner : nil;
	return (vc != nil && [vc isViewLoaded] && [vc view] == view) ? vc : nil;
}
void MBSetOwnerViewController(UIView *view, UIViewController *vc) { if (view) MBState(view)->owner = vc; }
UIView *MBSuperUIView(NSView *view)
{
	NSView *s = [view superview];
	return [s isKindOfClass:[UIView class]] ? (UIView *)s : nil;
}
UIWindow *MBWindowOf(NSView *view)
{
	for (NSView *v = view; v != nil; v = [v superview]) if ([v isKindOfClass:[UIWindow class]]) return (UIWindow *)v;
	return nil;
}

// ---------------------------------------------------------------------------------------------
// Crash reports. Darling's mldr turns a fatal signal into a silent "exit 1" (README, crash
// diagnosis), so UIKit installs handlers that print what happened before the process dies:
// the uncaught Objective-C exception (name, reason, call stack) or the signal and a backtrace.
// MACBOX_UIKIT_NO_CRASH_REPORT=1 leaves the default behaviour.
#include <execinfo.h>
#include <signal.h>
#include <unistd.h>
#include <sys/ucontext.h>
#include <dlfcn.h>
// Darling's backtrace() returns no frames here, so the report walks the frame-pointer chain from
// the faulting context itself and names each return address with dladdr().
static void MBReportPC(const char *what, void *pc)
{
	Dl_info info;
	char line[512];
	int n;
	if (pc && dladdr(pc, &info) && info.dli_sname)
		n = snprintf(line, sizeof line, "  %s %p %s + %ld (%s)\n", what, pc, info.dli_sname, (long)((char *)pc - (char *)info.dli_saddr), info.dli_fname ? strrchr(info.dli_fname, '/') + 1 : "?");
	else if (pc && dladdr(pc, &info))
		n = snprintf(line, sizeof line, "  %s %p (%s + %#lx)\n", what, pc, info.dli_fname ? strrchr(info.dli_fname, '/') + 1 : "?", (unsigned long)((char *)pc - (char *)info.dli_fbase));
	else n = snprintf(line, sizeof line, "  %s %p\n", what, pc);
	write(2, line, n);
}
static void MBSignalReport(int sig, siginfo_t *si, void *ctx)
{
	char msg[160];
	int n = snprintf(msg, sizeof msg, "[macbox-uikit] fatal signal %d (address %p); backtrace:\n", sig, si ? si->si_addr : NULL);
	write(2, msg, n);
	void *frames[64];
	int count = backtrace(frames, 64);
	if (count > 2) backtrace_symbols_fd(frames, count, 2);
	else if (ctx) {
		ucontext_t *uc = ctx;
		void *pc = (void *)uc->uc_mcontext->__ss.__rip;
		void **fp = (void **)uc->uc_mcontext->__ss.__rbp;
		MBReportPC("pc", pc);
		for (int i = 0; i < 32 && fp && ((uintptr_t)fp & 7) == 0; i++) {
			void *ret = fp[1];
			if (ret == NULL) break;
			MBReportPC("  ", ret);
			void **next = (void **)fp[0];
			if (next <= fp) break;
			fp = next;
		}
	}
	signal(sig, SIG_DFL);
	raise(sig);
}
static void MBExceptionReport(NSException *e)
{
	fprintf(stderr, "[macbox-uikit] uncaught exception %s: %s\n", [[e name] UTF8String], [[e reason] UTF8String]);
	for (NSString *line in [e callStackSymbols]) fprintf(stderr, "  %s\n", [line UTF8String]);
	fflush(stderr);
}
@interface MBCrashReport : NSObject
@end
@implementation MBCrashReport
+ (void)load
{
	if (getenv("MACBOX_UIKIT_NO_CRASH_REPORT")) return;
	NSSetUncaughtExceptionHandler(MBExceptionReport);
	int sigs[] = {SIGSEGV, SIGBUS, SIGILL, SIGFPE, SIGABRT};
	for (unsigned i = 0; i < sizeof sigs / sizeof sigs[0]; i++) {
		struct sigaction sa;
		memset(&sa, 0, sizeof sa);
		sa.sa_sigaction = MBSignalReport;
		sa.sa_flags = SA_SIGINFO;
		sigaction(sigs[i], &sa, NULL);
	}
}
@end

// ---------------------------------------------------------------------------------------------
// Run-soon and the coalesced update pass.
@interface NSObject (MacboxScrollInsets)
- (void)macbox_updateAdjustedInsets;
@end
static NSArray *MBModes(void)
{
	static NSArray *modes;
	if (modes == nil) modes = @[NSDefaultRunLoopMode, NSEventTrackingRunLoopMode, NSModalPanelRunLoopMode];
	return modes;
}

@interface MBRunner : NSObject
@end
@implementation MBRunner
+ (void)runBlock:(void (^)(void))block { block(); MacboxUIKitScheduleUpdate(); }
+ (void)fireUpdate { extern BOOL MBUpdateScheduled; MBUpdateScheduled = NO; MacboxUIKitUpdateNow(nil); }
@end

void MacboxUIKitRunSoon(void (^block)(void))
{
	[MBRunner performSelector:@selector(runBlock:) withObject:[block copy] afterDelay:0 inModes:MBModes()];
}

BOOL MBUpdateScheduled;
void MacboxUIKitScheduleUpdate(void)
{
	if (MBUpdateScheduled) return;
	MBUpdateScheduled = YES;
	[MBRunner performSelector:@selector(fireUpdate) withObject:nil afterDelay:0 inModes:MBModes()];
}

unsigned long MBFrameChangeCount;
static int gUpdateDepth;

static Class gScrollViewClass;
static void MBLayoutRecursive(UIView *view)
{
	if (gScrollViewClass == Nil) gScrollViewClass = NSClassFromString(@"UIScrollView");
	if ([view isKindOfClass:gScrollViewClass]) [(id)view macbox_updateAdjustedInsets]; // safe area -> adjustedContentInset
	if (view->_uiNeedsLayout) {
		view->_uiNeedsLayout = NO;
		UIViewController *vc = MBOwnerViewController(view);
		[vc viewWillLayoutSubviews];
		[view layoutSubviews];
		[vc viewDidLayoutSubviews];
	}
	for (NSView *sub in [[view subviews] copy])
		if ([sub isKindOfClass:[UIView class]] && ![sub isHidden]) MBLayoutRecursive((UIView *)sub);
}

static UIView *MBTopUIView(NSView *view)
{
	UIView *top = nil;
	for (NSView *v = view; v != nil; v = [v superview]) if ([v isKindOfClass:[UIView class]]) top = (UIView *)v;
	return top;
}

static void MBUpdateTree(UIView *root)
{
	for (int round = 0; round < 4; round++) {
		MacboxUIKitSolveConstraints(root);
		unsigned long before = MBFrameChangeCount;
		MBLayoutRecursive(root);
		if (MBFrameChangeCount == before) break;
	}
}

void MacboxUIKitUpdateNow(NSView *view)
{
	if (gUpdateDepth > 0) { if (view) { UIView *top = MBTopUIView(view); if (top) MBLayoutRecursive(top); } return; }
	gUpdateDepth++;
	@try {
		NSMutableArray *roots = [NSMutableArray array];
		if (view != nil) { UIView *top = MBTopUIView(view); if (top) [roots addObject:top]; }
		else for (NSWindow *w in [NSApp windows]) if ([[w contentView] isKindOfClass:[UIView class]]) [roots addObject:[w contentView]];
		for (UIView *root in roots) {
			MBUpdateTree(root);
			[[root window] displayIfNeeded];
		}
	} @finally { gUpdateDepth--; }
}

// ---------------------------------------------------------------------------------------------
// Drawing helpers
static char kNSFontKey;
NSFont *MBNSFont(UIFont *font)
{
	if (font == nil) font = [UIFont systemFontOfSize:17];
	NSFont *f = objc_getAssociatedObject(font, &kNSFontKey);
	if (f == nil) { f = [font nsFont]; if (f) objc_setAssociatedObject(font, &kNSFontKey, f, OBJC_ASSOCIATION_RETAIN_NONATOMIC); }
	return f;
}
NSColor *MBNSColor(UIColor *color) { return color ? [color nsColor] : [NSColor blackColor]; }
UIColor *MBColor(int r, int g, int b, CGFloat a) { return [UIColor colorWithRed:r / 255.0 green:g / 255.0 blue:b / 255.0 alpha:a]; }

// Measured through NSAttributedString: the June Cocotron's -[NSString sizeWithAttributes:]
// under-measures strings with repeated letters ("Hell" and "Hello" both 27 pt at 17 pt, where
// -[NSAttributedString size] gives 31 and 41, matching what -drawAtPoint: draws).
CGSize MBTextSize(NSString *s, UIFont *font)
{
	if ([s length] == 0) return CGSizeMake(0, MBLineHeight(font));
	NSAttributedString *a = [[NSAttributedString alloc] initWithString:s attributes:@{ NSFontAttributeName: MBNSFont(font) }];
	NSSize z = [a size];
	return CGSizeMake(ceil(z.width), ceil(z.height));
}
CGFloat MBLineHeight(UIFont *font)
{
	NSFont *f = MBNSFont(font);
	CGFloat h = [f ascender] - [f descender];
	if (h <= 0) h = [font pointSize] * 1.2;
	return ceil(h);
}
void MBDrawText(NSString *s, UIFont *font, UIColor *color, CGPoint p)
{
	if ([s length] == 0) return;
	if (MBDrawAlpha < 1 && UIGraphicsGetCurrentContext() == MBDrawAlphaContext && color) {
		CGFloat r = 0, g = 0, b = 0, a = 1;
		[color getRed:&r green:&g blue:&b alpha:&a];
		color = [UIColor colorWithRed:r green:g blue:b alpha:a * MBDrawAlpha];
	}
	[s drawAtPoint:NSMakePoint(p.x, p.y) withAttributes:@{ NSFontAttributeName: MBNSFont(font), NSForegroundColorAttributeName: MBNSColor(color ?: [UIColor blackColor]) }];
}
NSString *MBTruncate(NSString *s, UIFont *font, CGFloat width)
{
	if (MBTextSize(s, font).width <= width + 0.5) return s;
	NSUInteger lo = 0, hi = [s length];
	while (lo < hi) { // longest prefix that fits with an ellipsis
		NSUInteger mid = (lo + hi + 1) / 2;
		NSString *t = [[s substringToIndex:mid] stringByAppendingString:@"…"];
		if (MBTextSize(t, font).width <= width + 0.5) lo = mid; else hi = mid - 1;
	}
	return [[s substringToIndex:lo] stringByAppendingString:@"…"];
}
void MBSetFill(CGContextRef c, UIColor *color)
{
	CGFloat r = 0, g = 0, b = 0, a = 1;
	[color getRed:&r green:&g blue:&b alpha:&a];
	if (c == MBDrawAlphaContext) a *= MBDrawAlpha; // the view's effective alpha (MacboxUIKitAnimation.m)
	CGContextSetRGBFillColor(c, r, g, b, a);
}
void MBSetStroke(CGContextRef c, UIColor *color)
{
	CGFloat r = 0, g = 0, b = 0, a = 1;
	[color getRed:&r green:&g blue:&b alpha:&a];
	if (c == MBDrawAlphaContext) a *= MBDrawAlpha;
	CGContextSetRGBStrokeColor(c, r, g, b, a);
}
void MBAddRoundedRect(CGContextRef c, CGRect r, CGFloat radius)
{
	radius = fmin(radius, fmin(r.size.width, r.size.height) / 2);
	CGFloat x0 = CGRectGetMinX(r), x1 = CGRectGetMaxX(r), y0 = CGRectGetMinY(r), y1 = CGRectGetMaxY(r);
	CGContextMoveToPoint(c, x0 + radius, y0);
	CGContextAddArcToPoint(c, x1, y0, x1, y1, radius);
	CGContextAddArcToPoint(c, x1, y1, x0, y1, radius);
	CGContextAddArcToPoint(c, x0, y1, x0, y0, radius);
	CGContextAddArcToPoint(c, x0, y0, x1, y0, radius);
	CGContextClosePath(c);
}
void MBFillRoundedRect(CGContextRef c, CGRect r, CGFloat radius, UIColor *color)
{
	MBSetFill(c, color);
	CGContextBeginPath(c);
	MBAddRoundedRect(c, r, radius);
	CGContextFillPath(c);
}
void MBDrawImage(CGContextRef c, CGImageRef image, CGRect r)
{
	if (image == NULL) return;
	CGContextSaveGState(c);
	CGContextTranslateCTM(c, 0, r.origin.y + r.size.height);
	CGContextScaleCTM(c, 1, -1);
	CGContextDrawImage(c, CGRectMake(r.origin.x, 0, r.size.width, r.size.height), image);
	CGContextRestoreGState(c);
}
UIColor *MBTintColor(UIView *view)
{
	for (NSView *v = view; v != nil; v = [v superview]) {
		if (![v isKindOfClass:[UIView class]]) break;
		MBViewState *s = MBStateIfAny((UIView *)v);
		if (s && s->tintColor) return s->tintColor;
	}
	return [UIColor systemBlueColor];
}

// ---------------------------------------------------------------------------------------------
const CGFloat UIViewNoIntrinsicMetric = -1;
const CGSize UILayoutFittingCompressedSize = {0, 0};
const CGSize UILayoutFittingExpandedSize = {1e6, 1e6};
NSString *const UIKeyboardFrameBeginUserInfoKey = @"UIKeyboardFrameBeginUserInfoKey";
NSString *const UIKeyboardFrameEndUserInfoKey = @"UIKeyboardFrameEndUserInfoKey";
NSString *const UIKeyboardAnimationDurationUserInfoKey = @"UIKeyboardAnimationDurationUserInfoKey";
NSString *const UIKeyboardAnimationCurveUserInfoKey = @"UIKeyboardAnimationCurveUserInfoKey";
NSString *const UIKeyboardIsLocalUserInfoKey = @"UIKeyboardIsLocalUserInfoKey";


static IMP gOrigSetNeedsLayout, gOrigLayoutIfNeeded, gOrigUIViewAddSubview;

@implementation UIView (MacboxAdditions)

+ (void)load
{
	static dispatch_once_t once;
	dispatch_once(&once, ^{
		gOrigSetNeedsLayout = MBSwizzle(self, @selector(setNeedsLayout), imp_implementationWithBlock(^(UIView *v) {
			((void (*)(id, SEL))gOrigSetNeedsLayout)(v, @selector(setNeedsLayout));
			MacboxUIKitScheduleUpdate();
		}));
		gOrigLayoutIfNeeded = MBSwizzle(self, @selector(layoutIfNeeded), imp_implementationWithBlock(^(UIView *v) {
			MacboxUIKitUpdateNow(v);
		}));
		gOrigUIViewAddSubview = MBSwizzle(self, @selector(addSubview:), imp_implementationWithBlock(^(UIView *v, NSView *sub) {
			((void (*)(id, SEL, id))gOrigUIViewAddSubview)(v, @selector(addSubview:), sub);
			if ([sub isKindOfClass:[UIView class]]) { [(UIView *)sub setNeedsLayout]; [(UIView *)sub didMoveToSuperview]; }
		}));
	});
}

- (UIView *)macbox_superview { return MBSuperUIView(self); }
- (UIWindow *)macbox_uiWindow { return MBWindowOf(self); }

// Frame changes: lay out again when the size changes, and redraw both the old and the new area
// in the superview (Cocotron does not invalidate the superview when a subview moves).
static void MBInvalidateMove(UIView *v, NSRect old, NSRect now)
{
	NSView *sup = [v superview];
	if (sup) { [sup setNeedsDisplayInRect:old]; [sup setNeedsDisplayInRect:now]; }
	[v setNeedsDisplay:YES];
	MacboxUIKitScheduleUpdate();
}
// Animation (MacboxUIKitAnimation.m): while a view takes part in an animation its model frame
// and its on-screen frame differ; MBAnimSet keeps both. MBAnimPassThrough is the view whose
// on-screen value the engine is writing: its setters go straight to NSView.
static void MBAnimatedFrame(UIView *v, NSRect old, NSRect frame, void (^apply)(void))
{
	double nv[4] = {frame.origin.x, frame.origin.y, frame.size.width, frame.size.height};
	MBAnimSet(v, MBPropFrame, nv, ^{
		__unsafe_unretained UIView *prev = MBAnimPassThrough;
		MBAnimPassThrough = v;
		apply();
		MBAnimPassThrough = prev;
		if (!NSEqualRects(old, frame)) {
			MBFrameChangeCount++;
			if (!NSEqualSizes(old.size, frame.size)) [v setNeedsLayout];
			MBInvalidateMove(v, old, frame);
		}
	});
}
- (void)setFrame:(NSRect)frame
{
	if (self == MBAnimPassThrough) { [super setFrame:frame]; return; }
	NSRect old = [self frame];
	if (MBAnimInvolved(self, MBPropFrame)) { MBAnimatedFrame(self, old, frame, ^{ [super setFrame:frame]; }); return; }
	[super setFrame:frame];
	if (!NSEqualRects(old, frame)) {
		MBFrameChangeCount++;
		if (!NSEqualSizes(old.size, frame.size)) [self setNeedsLayout];
		MBInvalidateMove(self, old, frame);
	}
}
- (void)setFrameSize:(NSSize)size
{
	if (self == MBAnimPassThrough) { [super setFrameSize:size]; return; }
	NSRect old = [self frame];
	if (MBAnimInvolved(self, MBPropFrame)) { NSRect f = old; f.size = size; MBAnimatedFrame(self, old, f, ^{ [super setFrame:f]; }); return; }
	[super setFrameSize:size];
	if (!NSEqualSizes(old.size, size)) { MBFrameChangeCount++; [self setNeedsLayout]; MBInvalidateMove(self, old, [self frame]); }
}
- (void)setFrameOrigin:(NSPoint)p
{
	if (self == MBAnimPassThrough) { [super setFrameOrigin:p]; return; }
	NSRect old = [self frame];
	if (MBAnimInvolved(self, MBPropFrame)) { NSRect f = old; f.origin = p; MBAnimatedFrame(self, old, f, ^{ [super setFrame:f]; }); return; }
	[super setFrameOrigin:p];
	if (!NSEqualPoints(old.origin, p)) { MBFrameChangeCount++; MBInvalidateMove(self, old, [self frame]); }
}
- (void)setHidden:(BOOL)hidden
{
	BOOL was = [self isHidden];
	[super setHidden:hidden];
	if (was != hidden) { [self setNeedsDisplay:YES]; [[self superview] setNeedsDisplayInRect:[self frame]]; [MBSuperUIView(self) setNeedsLayout]; MacboxUIKitScheduleUpdate(); }
}

- (UIViewContentMode)contentMode { MBViewState *s = MBStateIfAny(self); return s ? s->contentMode : UIViewContentModeScaleToFill; }
- (void)setContentMode:(UIViewContentMode)m { MBState(self)->contentMode = m; [self setNeedsDisplay:YES]; }
- (UIColor *)tintColor { return MBTintColor(self); }
- (void)setTintColor:(UIColor *)c { MBState(self)->tintColor = c; [self setNeedsDisplay:YES]; for (NSView *v in [self subviews]) [v setNeedsDisplay:YES]; }
- (UIEdgeInsets)layoutMargins
{
	MBViewState *s = MBStateIfAny(self);
	if (s && s->marginsSet) return s->layoutMargins;
	if (MBOwnerViewController(self) != nil) return UIEdgeInsetsMake(8, 16, 8, 16); // a controller's root view
	return UIEdgeInsetsMake(8, 8, 8, 8);
}
- (void)setLayoutMargins:(UIEdgeInsets)m { MBViewState *s = MBState(self); s->layoutMargins = m; s->marginsSet = YES; [self layoutMarginsDidChange]; [self setNeedsLayout]; }
- (BOOL)preservesSuperviewLayoutMargins { return NO; }
- (void)setPreservesSuperviewLayoutMargins:(BOOL)v {}
- (UIEdgeInsets)safeAreaInsets { return MBSafeAreaInsets(self); } // MacboxUIKitScene.m
- (void)layoutMarginsDidChange {}
- (void)safeAreaInsetsDidChange {}
- (void)setOpaque:(BOOL)o { MBState(self)->opaque = o; }
- (BOOL)isExclusiveTouch { MBViewState *s = MBStateIfAny(self); return s ? s->exclusiveTouch : NO; }
- (void)setExclusiveTouch:(BOOL)v { MBState(self)->exclusiveTouch = v; }

- (void)setNeedsDisplay { [self setNeedsDisplay:YES]; MacboxUIKitScheduleUpdate(); }
- (CGSize)sizeThatFits:(CGSize)size { return [self bounds].size; }
- (void)sizeToFit
{
	CGSize s = [self sizeThatFits:CGSizeMake(CGFLOAT_MAX, CGFLOAT_MAX)];
	NSRect f = [self frame];
	f.size = s;
	[self setFrame:f];
}
- (CGSize)intrinsicContentSize { return CGSizeMake(UIViewNoIntrinsicMetric, UIViewNoIntrinsicMetric); }
- (void)invalidateIntrinsicContentSize { [MBSuperUIView(self) setNeedsLayout]; [self setNeedsLayout]; MacboxUIKitScheduleUpdate(); }

static void MBAttach(UIView *parent, NSView *view)
{
	if ([view isKindOfClass:[UIView class]]) {
		UIWindow *w = MBWindowOf(parent);
		if (w) [(UIView *)view attachToWindow:w];
		[(UIView *)view setNeedsLayout];
	}
	[parent setNeedsLayout];
}
- (void)insertSubview:(UIView *)view atIndex:(NSInteger)index
{
	NSArray *subs = [self subviews];
	if (index < 0) index = 0;
	if ((NSUInteger)index >= [subs count]) { [self addSubview:view]; return; }
	NSView *rel = subs[index];
	if (rel == view) return;
	[view removeFromSuperview];
	[self addSubview:view positioned:NSWindowBelow relativeTo:rel];
	MBAttach(self, view);
}
- (void)insertSubview:(UIView *)view aboveSubview:(UIView *)sibling
{
	if (sibling == nil || [sibling superview] != self) { [self addSubview:view]; return; }
	[view removeFromSuperview];
	[self addSubview:view positioned:NSWindowAbove relativeTo:sibling];
	MBAttach(self, view);
}
- (void)insertSubview:(UIView *)view belowSubview:(UIView *)sibling
{
	if (sibling == nil || [sibling superview] != self) { [self addSubview:view]; return; }
	[view removeFromSuperview];
	[self addSubview:view positioned:NSWindowBelow relativeTo:sibling];
	MBAttach(self, view);
}
- (void)bringSubviewToFront:(UIView *)view
{
	if ([view superview] != self || [[self subviews] lastObject] == view) return;
	NSView *keep = view;
	[keep removeFromSuperviewWithoutNeedingDisplay];
	[self addSubview:keep];
	[self setNeedsDisplay:YES];
}
- (void)sendSubviewToBack:(UIView *)view
{
	if ([view superview] != self || [[self subviews] firstObject] == view) return;
	NSView *keep = view;
	[keep removeFromSuperviewWithoutNeedingDisplay];
	[self insertSubview:(UIView *)keep atIndex:0];
	[self setNeedsDisplay:YES];
}
- (void)exchangeSubviewAtIndex:(NSInteger)a withSubviewAtIndex:(NSInteger)b
{
	NSArray *subs = [self subviews];
	if (a == b || a < 0 || b < 0 || (NSUInteger)a >= [subs count] || (NSUInteger)b >= [subs count]) return;
	NSView *va = subs[a], *vb = subs[b];
	NSInteger lo = MIN(a, b), hi = MAX(a, b);
	NSView *vlo = lo == a ? va : vb, *vhi = lo == a ? vb : va;
	[vhi removeFromSuperviewWithoutNeedingDisplay];
	[self insertSubview:(UIView *)vhi atIndex:lo];
	[vlo removeFromSuperviewWithoutNeedingDisplay];
	[self insertSubview:(UIView *)vlo atIndex:hi];
}
- (void)didMoveToSuperview {}
- (void)didMoveToWindow {}

- (BOOL)canBecomeFirstResponder { return NO; }
- (BOOL)isFirstResponder { return [self window] != nil && [[self window] firstResponder] == self; }
- (BOOL)endEditing:(BOOL)force
{
	NSResponder *fr = [[self window] firstResponder];
	if ([fr isKindOfClass:[UIView class]] && ((UIView *)fr == self || [(UIView *)fr isDescendantOf:self]))
		return [fr resignFirstResponder];
	return YES;
}

// Animations: MacboxUIKitAnimation.m

@end

// ---------------------------------------------------------------------------------------------
@implementation UIWindow (MacboxAdditions)
+ (UIWindow *)macbox_windowForView:(NSView *)view { return MBWindowOf(view); }
@end

@implementation UIApplication (MacboxAdditions)
- (NSArray *)windows
{
	NSMutableArray *a = [NSMutableArray array];
	for (NSWindow *w in [NSApp windows]) if ([[w contentView] isKindOfClass:[UIWindow class]]) [a addObject:[w contentView]];
	return a;
}
- (UIWindow *)keyWindow
{
	NSArray *ws = [self windows];
	for (UIWindow *w in ws) if ([w isKeyWindow]) return w;
	return [ws firstObject];
}
static id MBResponderFor(SEL action, id start)
{
	for (id r = start; r != nil; ) {
		if ([r respondsToSelector:action]) return r;
		if ([r isKindOfClass:[UIView class]]) {
			UIViewController *vc = MBOwnerViewController(r);
			r = vc ?: (id)MBSuperUIView(r);
			if (r == nil && [start isKindOfClass:[UIView class]]) r = [UIApplication sharedApplication];
		} else if ([r isKindOfClass:[UIViewController class]]) {
			UIViewController *vc = r;
			id next = MBSuperUIView([vc view]);
			r = next ?: (id)[vc parentViewController] ?: (id)[vc presentingViewController] ?: (id)[UIApplication sharedApplication];
		} else if ([r isKindOfClass:[UIApplication class]]) {
			r = [(UIApplication *)r delegate];
			if (r != nil && [r respondsToSelector:action]) return r;
			return nil;
		} else return nil;
	}
	return nil;
}
- (BOOL)sendAction:(SEL)action to:(id)target from:(id)sender forEvent:(UIEvent *)event
{
	if (target == nil) {
		NSResponder *fr = [[[self keyWindow] window] firstResponder];
		id start = [fr isKindOfClass:[UIView class]] ? fr : (id)[[self keyWindow] rootViewController];
		if ([sender isKindOfClass:[UIView class]]) start = sender;
		target = MBResponderFor(action, start);
		if (target == nil) target = MBResponderFor(action, [[self keyWindow] rootViewController]);
	}
	if (target == nil) return NO;
	((void (*)(id, SEL, id, id))objc_msgSend)(target, action, sender, event);
	MacboxUIKitScheduleUpdate();
	return YES;
}
- (BOOL)isIdleTimerDisabled { return YES; }
- (void)setIdleTimerDisabled:(BOOL)v {}
- (NSInteger)applicationIconBadgeNumber { return 0; }
- (void)setApplicationIconBadgeNumber:(NSInteger)n {}
@end

// UIScreen: [UIScreen mainScreen].bounds is the configured device screen (MacboxUIKitScene.m):
// 393x852 points by default, MACBOX_UIKIT_SCREEN=WxH for another size, =native for the X screen.
static IMP gOrigScreenBounds;
@interface MBScreenSize : NSObject
@end
@implementation MBScreenSize
+ (void)load
{
	gOrigScreenBounds = MBSwizzle([UIScreen class], @selector(bounds), imp_implementationWithBlock(^CGRect(UIScreen *s) {
		CGSize z;
		if (s == [UIScreen mainScreen] && MBScreenConfiguredSize(&z)) return CGRectMake(0, 0, z.width, z.height);
		return ((CGRect (*)(id, SEL))gOrigScreenBounds)(s, @selector(bounds));
	}));
}
@end

@implementation UIColor (MacboxAdditions)
+ (UIColor *)colorWithHue:(CGFloat)h saturation:(CGFloat)s brightness:(CGFloat)v alpha:(CGFloat)a
{
	h = fmod(fmax(h, 0), 1.0) * 6;
	int i = (int)floor(h);
	CGFloat f = h - i, p = v * (1 - s), q = v * (1 - s * f), t = v * (1 - s * (1 - f)), r, g, b;
	switch (i % 6) {
	case 0: r = v; g = t; b = p; break;
	case 1: r = q; g = v; b = p; break;
	case 2: r = p; g = v; b = t; break;
	case 3: r = p; g = q; b = v; break;
	case 4: r = t; g = p; b = v; break;
	default: r = v; g = p; b = q; break;
	}
	return [UIColor colorWithRed:r green:g blue:b alpha:a];
}
+ (UIColor *)colorWithDynamicProvider:(UIColor * (^)(id))provider { return provider(nil); } // light appearance only
+ (UIColor *)colorNamed:(NSString *)name { return nil; }
+ (UIColor *)darkGrayColor { return [self colorWithWhite:1.0 / 3 alpha:1]; }
+ (UIColor *)lightGrayColor { return [self colorWithWhite:2.0 / 3 alpha:1]; }
+ (UIColor *)grayColor { return [self colorWithWhite:0.5 alpha:1]; }
+ (UIColor *)cyanColor { return [self colorWithRed:0 green:1 blue:1 alpha:1]; }
+ (UIColor *)yellowColor { return [self colorWithRed:1 green:1 blue:0 alpha:1]; }
+ (UIColor *)magentaColor { return [self colorWithRed:1 green:0 blue:1 alpha:1]; }
+ (UIColor *)orangeColor { return [self colorWithRed:1 green:0.5 blue:0 alpha:1]; }
+ (UIColor *)purpleColor { return [self colorWithRed:0.5 green:0 blue:0.5 alpha:1]; }
+ (UIColor *)brownColor { return [self colorWithRed:0.6 green:0.4 blue:0.2 alpha:1]; }
// Light-appearance values of the system colours (Apple Human Interface Guidelines, "Color").
+ (UIColor *)systemRedColor { return MBColor(255, 59, 48, 1); }
+ (UIColor *)systemGreenColor { return MBColor(52, 199, 89, 1); }
+ (UIColor *)systemBlueColor { return MBColor(0, 122, 255, 1); }
+ (UIColor *)systemOrangeColor { return MBColor(255, 149, 0, 1); }
+ (UIColor *)systemYellowColor { return MBColor(255, 204, 0, 1); }
+ (UIColor *)systemPinkColor { return MBColor(255, 45, 85, 1); }
+ (UIColor *)systemPurpleColor { return MBColor(175, 82, 222, 1); }
+ (UIColor *)systemTealColor { return MBColor(48, 176, 199, 1); }
+ (UIColor *)systemIndigoColor { return MBColor(88, 86, 214, 1); }
+ (UIColor *)systemMintColor { return MBColor(0, 199, 190, 1); }
+ (UIColor *)systemCyanColor { return MBColor(50, 173, 230, 1); }
+ (UIColor *)systemBrownColor { return MBColor(162, 132, 94, 1); }
+ (UIColor *)systemGrayColor { return MBColor(142, 142, 147, 1); }
+ (UIColor *)systemGray2Color { return MBColor(174, 174, 178, 1); }
+ (UIColor *)systemGray3Color { return MBColor(199, 199, 204, 1); }
+ (UIColor *)systemGray4Color { return MBColor(209, 209, 214, 1); }
+ (UIColor *)systemGray5Color { return MBColor(229, 229, 234, 1); }
+ (UIColor *)systemGray6Color { return MBColor(242, 242, 247, 1); }
+ (UIColor *)labelColor { return [self colorWithWhite:0 alpha:1]; }
+ (UIColor *)secondaryLabelColor { return MBColor(60, 60, 67, 0.6); }
+ (UIColor *)tertiaryLabelColor { return MBColor(60, 60, 67, 0.3); }
+ (UIColor *)quaternaryLabelColor { return MBColor(60, 60, 67, 0.18); }
+ (UIColor *)placeholderTextColor { return MBColor(60, 60, 67, 0.3); }
+ (UIColor *)linkColor { return [self systemBlueColor]; }
+ (UIColor *)separatorColor { return MBColor(60, 60, 67, 0.29); }
+ (UIColor *)opaqueSeparatorColor { return MBColor(198, 198, 200, 1); }
+ (UIColor *)systemBackgroundColor { return [self colorWithWhite:1 alpha:1]; }
+ (UIColor *)secondarySystemBackgroundColor { return MBColor(242, 242, 247, 1); }
+ (UIColor *)tertiarySystemBackgroundColor { return [self colorWithWhite:1 alpha:1]; }
+ (UIColor *)systemGroupedBackgroundColor { return MBColor(242, 242, 247, 1); }
+ (UIColor *)secondarySystemGroupedBackgroundColor { return [self colorWithWhite:1 alpha:1]; }
+ (UIColor *)systemFillColor { return MBColor(120, 120, 128, 0.2); }
+ (UIColor *)secondarySystemFillColor { return MBColor(120, 120, 128, 0.16); }
+ (UIColor *)tintColor { return [self systemBlueColor]; }
@end

// ---------------------------------------------------------------------------------------------
UIFontTextStyle const UIFontTextStyleLargeTitle = @"UICTFontTextStyleTitle0";
UIFontTextStyle const UIFontTextStyleTitle1 = @"UICTFontTextStyleTitle1";
UIFontTextStyle const UIFontTextStyleTitle2 = @"UICTFontTextStyleTitle2";
UIFontTextStyle const UIFontTextStyleTitle3 = @"UICTFontTextStyleTitle3";
UIFontTextStyle const UIFontTextStyleHeadline = @"UICTFontTextStyleHeadline";
UIFontTextStyle const UIFontTextStyleSubheadline = @"UICTFontTextStyleSubhead";
UIFontTextStyle const UIFontTextStyleBody = @"UICTFontTextStyleBody";
UIFontTextStyle const UIFontTextStyleCallout = @"UICTFontTextStyleCallout";
UIFontTextStyle const UIFontTextStyleFootnote = @"UICTFontTextStyleFootnote";
UIFontTextStyle const UIFontTextStyleCaption1 = @"UICTFontTextStyleCaption1";
UIFontTextStyle const UIFontTextStyleCaption2 = @"UICTFontTextStyleCaption2";
const UIFontWeight UIFontWeightUltraLight = -0.8;
const UIFontWeight UIFontWeightThin = -0.6;
const UIFontWeight UIFontWeightLight = -0.4;
const UIFontWeight UIFontWeightRegular = 0;
const UIFontWeight UIFontWeightMedium = 0.23;
const UIFontWeight UIFontWeightSemibold = 0.3;
const UIFontWeight UIFontWeightBold = 0.4;
const UIFontWeight UIFontWeightHeavy = 0.56;
const UIFontWeight UIFontWeightBlack = 0.62;

static BOOL MBFontIsBold(UIFont *f)
{
	Ivar iv = class_getInstanceVariable([UIFont class], "_bold");
	return iv ? *(BOOL *)((char *)(__bridge void *)f + ivar_getOffset(iv)) : NO;
}

@implementation UIFont (MacboxAdditions)
+ (UIFont *)preferredFontForTextStyle:(UIFontTextStyle)style
{
	// Default ("Large") Dynamic Type sizes.
	NSDictionary *sizes = @{ UIFontTextStyleLargeTitle: @34, UIFontTextStyleTitle1: @28, UIFontTextStyleTitle2: @22,
		UIFontTextStyleTitle3: @20, UIFontTextStyleHeadline: @17, UIFontTextStyleSubheadline: @15,
		UIFontTextStyleBody: @17, UIFontTextStyleCallout: @16, UIFontTextStyleFootnote: @13,
		UIFontTextStyleCaption1: @12, UIFontTextStyleCaption2: @11 };
	CGFloat size = [sizes[style] doubleValue] ?: 17;
	return [style isEqual:UIFontTextStyleHeadline] ? [UIFont boldSystemFontOfSize:size] : [UIFont systemFontOfSize:size];
}
+ (UIFont *)systemFontOfSize:(CGFloat)s weight:(UIFontWeight)w { return w >= UIFontWeightSemibold - 0.01 ? [self boldSystemFontOfSize:s] : [self systemFontOfSize:s]; }
+ (UIFont *)italicSystemFontOfSize:(CGFloat)s { return [self systemFontOfSize:s]; }
+ (UIFont *)monospacedDigitSystemFontOfSize:(CGFloat)s weight:(UIFontWeight)w { return [self systemFontOfSize:s weight:w]; }
+ (UIFont *)monospacedSystemFontOfSize:(CGFloat)s weight:(UIFontWeight)w { return [self fontWithName:@"DejaVu Sans Mono" size:s]; }
+ (CGFloat)systemFontSize { return 14; }
+ (CGFloat)labelFontSize { return 17; }
+ (CGFloat)buttonFontSize { return 18; }
- (UIFont *)fontWithSize:(CGFloat)size
{
	if ([self fontName] != nil) return [UIFont fontWithName:[self fontName] size:size];
	return MBFontIsBold(self) ? [UIFont boldSystemFontOfSize:size] : [UIFont systemFontOfSize:size];
}
- (CGFloat)lineHeight { return MBLineHeight(self); }
- (CGFloat)capHeight { return [MBNSFont(self) capHeight]; }
- (CGFloat)xHeight { return [MBNSFont(self) xHeight]; }
- (CGFloat)leading { return 0; }
- (NSString *)familyName { return [MBNSFont(self) familyName] ?: @"System Font"; }
@end

// ---------------------------------------------------------------------------------------------
// UILabel: multi-line wrapping, truncation, alignment and vertical centring (upstream draws one
// left-aligned run of text from the top of the bounds and ignores textAlignment).
@interface MBLabelState : NSObject {
@public
	NSInteger lines;
	NSLineBreakMode lineBreak;
	BOOL adjusts, highlighted, disabled, dynamic;
	CGFloat minScale, maxWidth;
	UIColor *highlightedColor;
	NSAttributedString *attributed;
}
@end
@implementation MBLabelState
- (instancetype)init { self = [super init]; if (self) { lines = 1; lineBreak = NSLineBreakByTruncatingTail; } return self; }
@end
static char kLabelKey;
static MBLabelState *MBLabel(UILabel *l)
{
	MBLabelState *s = objc_getAssociatedObject(l, &kLabelKey);
	if (s == nil) { s = [MBLabelState new]; objc_setAssociatedObject(l, &kLabelKey, s, OBJC_ASSOCIATION_RETAIN_NONATOMIC); }
	return s;
}

// Greedy word wrap into at most maxLines lines (0 = unlimited); the last line is truncated.
static NSArray *MBWrap(NSString *text, UIFont *font, CGFloat width, NSInteger maxLines)
{
	NSMutableArray *out = [NSMutableArray array];
	if ([text length] == 0) return out;
	if (maxLines == 1 || width <= 0 || width >= 1e5) {
		for (NSString *para in [text componentsSeparatedByString:@"\n"]) {
			[out addObject:para];
			if (maxLines > 0 && (NSInteger)[out count] >= maxLines) break;
		}
		if (maxLines == 1 && width > 0 && width < 1e5) out[0] = MBTruncate(out[0], font, width);
		return out;
	}
	for (NSString *para in [text componentsSeparatedByString:@"\n"]) {
		NSArray *words = [para componentsSeparatedByString:@" "];
		NSMutableString *line = [NSMutableString string];
		for (NSString *w in words) {
			NSString *candidate = [line length] ? [NSString stringWithFormat:@"%@ %@", line, w] : w;
			if ([line length] && MBTextSize(candidate, font).width > width) {
				[out addObject:[line copy]];
				[line setString:w];
			} else [line setString:candidate];
		}
		[out addObject:[line copy]];
	}
	if (maxLines > 0 && (NSInteger)[out count] > maxLines) {
		NSString *rest = [[out subarrayWithRange:NSMakeRange(maxLines - 1, [out count] - maxLines + 1)] componentsJoinedByString:@" "];
		[out removeObjectsInRange:NSMakeRange(maxLines - 1, [out count] - maxLines + 1)];
		[out addObject:MBTruncate(rest, font, width)];
	} else if ([out count]) {
		out[[out count] - 1] = MBTruncate([out lastObject], font, width);
	}
	return out;
}

static CGSize MBLabelFit(UILabel *l, CGFloat width)
{
	MBLabelState *s = MBLabel(l);
	NSString *text = [l text];
	if ([text length] == 0) return CGSizeZero;
	UIFont *font = [l font];
	NSArray *lines = MBWrap(text, font, s->lines == 1 ? 0 : width, s->lines);
	CGFloat w = 0;
	for (NSString *ln in lines) w = fmax(w, MBTextSize(ln, font).width);
	return CGSizeMake(ceil(w), MBLineHeight(font) * [lines count]);
}

@implementation UILabel (MacboxAdditions)
+ (void)load
{
	static IMP origSetText, origSetFont;
	MBSwizzle(self, @selector(drawRect:), imp_implementationWithBlock(^(UILabel *l, NSRect dirty) {
		MBDrawViewBackground(l, [l backgroundColor], dirty);
		MBLabelState *s = MBLabel(l);
		NSString *text = [l text];
		if ([text length] == 0) return;
		UIFont *font = [l font];
		NSRect b = [l bounds];
		NSArray *lines = MBWrap(text, font, b.size.width, s->lines);
		CGFloat lh = MBLineHeight(font), total = lh * [lines count];
		if (s->lines != 1 && total > b.size.height + 0.5) { // keep only the lines that fit
			NSInteger fit = MAX(1, (NSInteger)floor((b.size.height + 0.5) / lh));
			if (fit < (NSInteger)[lines count]) lines = MBWrap(text, font, b.size.width, fit);
			total = lh * [lines count];
		}
		CGFloat y = b.origin.y + floor((b.size.height - total) / 2);
		UIColor *color = s->disabled ? [UIColor colorWithWhite:0.6 alpha:1] : (s->highlighted && s->highlightedColor ? s->highlightedColor : [l textColor]);
		for (NSString *ln in lines) {
			CGFloat w = MBTextSize(ln, font).width, x = b.origin.x;
			NSTextAlignment a = [l textAlignment];
			if (a == NSTextAlignmentCenter) x += floor((b.size.width - w) / 2);
			else if (a == NSTextAlignmentRight) x += b.size.width - w;
			MBDrawText(ln, font, color, CGPointMake(x, y));
			y += lh;
		}
	}));
	MBSwizzle(self, @selector(sizeThatFits:), imp_implementationWithBlock(^CGSize(UILabel *l, CGSize size) {
		return MBLabelFit(l, size.width > 0 && size.width < 1e5 ? size.width : CGFLOAT_MAX);
	}));
	origSetText = MBSwizzle(self, @selector(setText:), imp_implementationWithBlock(^(UILabel *l, NSString *t) {
		((void (*)(id, SEL, id))origSetText)(l, @selector(setText:), t);
		[l invalidateIntrinsicContentSize];
	}));
	origSetFont = MBSwizzle(self, @selector(setFont:), imp_implementationWithBlock(^(UILabel *l, UIFont *f) {
		((void (*)(id, SEL, id))origSetFont)(l, @selector(setFont:), f);
		[l invalidateIntrinsicContentSize];
	}));
}
- (CGSize)intrinsicContentSize
{
	MBLabelState *s = MBLabel(self);
	CGFloat w = s->maxWidth > 0 ? s->maxWidth : (s->lines != 1 && [self bounds].size.width > 0 ? [self bounds].size.width : CGFLOAT_MAX);
	CGSize z = MBLabelFit(self, w);
	if ([[self text] length] == 0) z.height = 0;
	return z;
}
- (NSInteger)numberOfLines { return MBLabel(self)->lines; }
- (void)setNumberOfLines:(NSInteger)n { MBLabel(self)->lines = n; [self invalidateIntrinsicContentSize]; [self setNeedsDisplay:YES]; }
- (NSLineBreakMode)lineBreakMode { return MBLabel(self)->lineBreak; }
- (void)setLineBreakMode:(NSLineBreakMode)m { MBLabel(self)->lineBreak = m; }
- (BOOL)adjustsFontSizeToFitWidth { return MBLabel(self)->adjusts; }
- (void)setAdjustsFontSizeToFitWidth:(BOOL)v { MBLabel(self)->adjusts = v; }
- (CGFloat)minimumScaleFactor { return MBLabel(self)->minScale; }
- (void)setMinimumScaleFactor:(CGFloat)v { MBLabel(self)->minScale = v; }
- (CGFloat)preferredMaxLayoutWidth { return MBLabel(self)->maxWidth; }
- (void)setPreferredMaxLayoutWidth:(CGFloat)v { MBLabel(self)->maxWidth = v; [self invalidateIntrinsicContentSize]; }
- (UIColor *)highlightedTextColor { return MBLabel(self)->highlightedColor; }
- (void)setHighlightedTextColor:(UIColor *)c { MBLabel(self)->highlightedColor = c; }
- (BOOL)isHighlighted { return MBLabel(self)->highlighted; }
- (void)setHighlighted:(BOOL)h { MBLabel(self)->highlighted = h; [self setNeedsDisplay:YES]; }
- (BOOL)isEnabled { return !MBLabel(self)->disabled; }
- (void)setEnabled:(BOOL)e { MBLabel(self)->disabled = !e; [self setNeedsDisplay:YES]; }
- (BOOL)adjustsFontForContentSizeCategory { return MBLabel(self)->dynamic; }
- (void)setAdjustsFontForContentSizeCategory:(BOOL)v { MBLabel(self)->dynamic = v; }
- (NSAttributedString *)attributedText { return MBLabel(self)->attributed ?: ([self text] ? [[NSAttributedString alloc] initWithString:[self text]] : nil); }
- (void)setAttributedText:(NSAttributedString *)a { MBLabel(self)->attributed = [a copy]; [self setText:[a string]]; }
@end

// ---------------------------------------------------------------------------------------------
// UIButton: a title label (font/alignment holder, not a subview), images per state, intrinsic size.
@interface MBButtonState : NSObject {
@public
	UILabel *titleLabel;
	BOOL fontSet;
	NSMutableDictionary *images;
	UIEdgeInsets insets;
}
@end
@implementation MBButtonState
@end
static char kButtonKey;
MBButtonState *MBButton(UIButton *b);
MBButtonState *MBButton(UIButton *b)
{
	MBButtonState *s = objc_getAssociatedObject(b, &kButtonKey);
	if (s == nil) {
		s = [MBButtonState new];
		s->images = [NSMutableDictionary dictionary];
		objc_setAssociatedObject(b, &kButtonKey, s, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
	}
	return s;
}
// Font a button title uses: titleLabel.font once the app set one; else the system-button 15 pt,
// and for custom buttons the bold 22 pt the earlier macbox drawing used (kept so existing apps and
// screenshots do not change).
UIFont *MBButtonFont(UIButton *b);
UIFont *MBButtonFont(UIButton *b)
{
	MBButtonState *s = MBButton(b);
	if (s->fontSet && s->titleLabel) return [s->titleLabel font];
	return [b buttonType] == UIButtonTypeCustom ? [UIFont boldSystemFontOfSize:22] : [UIFont systemFontOfSize:15];
}

@interface MBButtonTitleLabel : UILabel
@property (nonatomic, weak) UIButton *button;
@end
@implementation MBButtonTitleLabel
- (void)setFont:(UIFont *)f { [super setFont:f]; UIButton *b = self.button; if (b) { MBButton(b)->fontSet = YES; [b invalidateIntrinsicContentSize]; [b setNeedsDisplay:YES]; } }
- (void)setText:(NSString *)t { UIButton *b = self.button; if (b) [b setTitle:t forState:UIControlStateNormal]; else [super setText:t]; }
- (NSString *)text { UIButton *b = self.button; return b ? [b titleForState:[b state]] : [super text]; }
- (void)setTextAlignment:(NSTextAlignment)a { [super setTextAlignment:a]; [self.button setNeedsDisplay:YES]; }
@end

@implementation UIButton (MacboxAdditions)
+ (void)load
{
	static IMP origSetTitle;
	origSetTitle = MBSwizzle(self, @selector(setTitle:forState:), imp_implementationWithBlock(^(UIButton *b, NSString *t, UIControlState st) {
		((void (*)(id, SEL, id, UIControlState))origSetTitle)(b, @selector(setTitle:forState:), t, st);
		[b invalidateIntrinsicContentSize];
		[b setNeedsDisplay:YES];
	}));
}
- (UILabel *)titleLabel
{
	MBButtonState *s = MBButton(self);
	if (s->titleLabel == nil) {
		MBButtonTitleLabel *l = [[MBButtonTitleLabel alloc] initWithFrame:CGRectZero];
		[l setFont:MBButtonFont(self)];
		l.button = self;
		[l setTextAlignment:NSTextAlignmentCenter];
		s->titleLabel = l;
	}
	return s->titleLabel;
}
- (NSString *)currentTitle { return [self titleForState:[self state]]; }
- (UIImage *)currentImage { return [self imageForState:[self state]]; }
- (void)setImage:(UIImage *)image forState:(UIControlState)state
{
	MBButtonState *s = MBButton(self);
	if (image) s->images[@(state)] = image; else [s->images removeObjectForKey:@(state)];
	[self invalidateIntrinsicContentSize];
	[self setNeedsDisplay:YES];
}
- (UIImage *)imageForState:(UIControlState)state
{
	MBButtonState *s = MBButton(self);
	return s->images[@(state)] ?: s->images[@(UIControlStateNormal)];
}
- (UIEdgeInsets)contentEdgeInsets { return MBButton(self)->insets; }
- (void)setContentEdgeInsets:(UIEdgeInsets)i { MBButton(self)->insets = i; [self invalidateIntrinsicContentSize]; }
+ (instancetype)systemButtonWithImage:(UIImage *)image target:(id)target action:(SEL)action
{
	UIButton *b = [self buttonWithType:UIButtonTypeSystem];
	[b setImage:image forState:UIControlStateNormal];
	if (action) [b addTarget:target action:action forControlEvents:UIControlEventTouchUpInside];
	return b;
}
- (CGSize)intrinsicContentSize
{
	NSString *t = [self titleForState:UIControlStateNormal];
	UIImage *img = [self imageForState:UIControlStateNormal];
	UIEdgeInsets in = MBButton(self)->insets;
	CGSize ts = [t length] ? MBTextSize(t, MBButtonFont(self)) : CGSizeZero;
	CGSize is = img ? [img size] : CGSizeZero;
	CGFloat w = ts.width + is.width + (ts.width > 0 && is.width > 0 ? 4 : 0);
	CGFloat h = fmax(ts.height, is.height);
	if ([self buttonType] != UIButtonTypeCustom) h = fmax(h + 12, 30);
	return CGSizeMake(ceil(w + in.left + in.right), ceil(h + in.top + in.bottom));
}
- (CGSize)sizeThatFits:(CGSize)size { return [self intrinsicContentSize]; }
@end

// ---------------------------------------------------------------------------------------------
@implementation UIFeedbackGenerator
- (void)prepare {}
@end
@implementation UIImpactFeedbackGenerator
- (instancetype)initWithStyle:(UIImpactFeedbackStyle)style { return [super init]; }
- (void)impactOccurred {}
- (void)impactOccurredWithIntensity:(CGFloat)i {}
@end
@implementation UISelectionFeedbackGenerator
- (void)selectionChanged {}
@end
@implementation UINotificationFeedbackGenerator
- (void)notificationOccurred:(UINotificationFeedbackType)t {}
@end

// ---------------------------------------------------------------------------------------------
@implementation NSValue (UIGeometryAdditions)
+ (NSValue *)valueWithCGPoint:(CGPoint)p { return [NSValue valueWithBytes:&p objCType:@encode(CGPoint)]; }
+ (NSValue *)valueWithCGSize:(CGSize)s { return [NSValue valueWithBytes:&s objCType:@encode(CGSize)]; }
+ (NSValue *)valueWithCGRect:(CGRect)r { return [NSValue valueWithBytes:&r objCType:@encode(CGRect)]; }
+ (NSValue *)valueWithCGAffineTransform:(CGAffineTransform)t { return [NSValue valueWithBytes:&t objCType:@encode(CGAffineTransform)]; }
+ (NSValue *)valueWithUIEdgeInsets:(UIEdgeInsets)i { return [NSValue valueWithBytes:&i objCType:@encode(UIEdgeInsets)]; }
- (CGPoint)CGPointValue { CGPoint p = CGPointZero; [self getValue:&p]; return p; }
- (CGSize)CGSizeValue { CGSize s = CGSizeZero; [self getValue:&s]; return s; }
- (CGRect)CGRectValue { CGRect r = CGRectZero; [self getValue:&r]; return r; }
- (CGAffineTransform)CGAffineTransformValue { CGAffineTransform t = CGAffineTransformIdentity; [self getValue:&t]; return t; }
- (UIEdgeInsets)UIEdgeInsetsValue { UIEdgeInsets i = UIEdgeInsetsZero; [self getValue:&i]; return i; }
@end

NSString *NSStringFromCGPoint(CGPoint p) { return [NSString stringWithFormat:@"{%g, %g}", p.x, p.y]; }
NSString *NSStringFromCGRect(CGRect r) { return [NSString stringWithFormat:@"{{%g, %g}, {%g, %g}}", r.origin.x, r.origin.y, r.size.width, r.size.height]; }
NSString *NSStringFromUIEdgeInsets(UIEdgeInsets i) { return [NSString stringWithFormat:@"{%g, %g, %g, %g}", i.top, i.left, i.bottom, i.right]; }
static int MBNumbers(NSString *s, double *out, int max)
{
	int n = 0;
	NSScanner *sc = [NSScanner scannerWithString:s ?: @""];
	NSCharacterSet *skip = [[NSCharacterSet characterSetWithCharactersInString:@"0123456789.-+eE"] invertedSet];
	while (n < max && ![sc isAtEnd]) {
		[sc scanCharactersFromSet:skip intoString:NULL];
		double d; if ([sc scanDouble:&d]) out[n++] = d; else break;
	}
	return n;
}
CGPoint CGPointFromString(NSString *s) { double v[2] = {0}; MBNumbers(s, v, 2); return CGPointMake(v[0], v[1]); }
CGSize CGSizeFromString(NSString *s) { double v[2] = {0}; MBNumbers(s, v, 2); return CGSizeMake(v[0], v[1]); }
CGRect CGRectFromString(NSString *s) { double v[4] = {0}; MBNumbers(s, v, 4); return CGRectMake(v[0], v[1], v[2], v[3]); }

@implementation UIView (MacboxAppearance)
static char kStyleKey;
- (UIUserInterfaceStyle)overrideUserInterfaceStyle { return (UIUserInterfaceStyle)[objc_getAssociatedObject(self, &kStyleKey) integerValue]; }
- (void)setOverrideUserInterfaceStyle:(UIUserInterfaceStyle)s { objc_setAssociatedObject(self, &kStyleKey, @(s), OBJC_ASSOCIATION_RETAIN_NONATOMIC); }
@end

// ---------------------------------------------------------------------------------------------
// CALayer styling (see MacboxUIKitAdditions.h).
@interface MBLayerStyle : NSObject {
@public
	CGFloat corner, border, shadowRadius;
	BOOL masks;
	float shadowOpacity;
	CGSize shadowOffset;
	CGColorRef background, borderColor, shadowColor;
	CGPathRef shadowPath;
	NSString *curve;
	NSUInteger masked;
	__weak UIView *view;
}
@end
@implementation MBLayerStyle
- (instancetype)init { self = [super init]; if (self) { shadowOffset = CGSizeMake(0, -3); masked = 15; } return self; }
- (void)dealloc { if (background) CGColorRelease(background); if (borderColor) CGColorRelease(borderColor); if (shadowColor) CGColorRelease(shadowColor); if (shadowPath) CGPathRelease(shadowPath); }
@end
static char kLayerStyleKey, kViewLayerKey;
static MBLayerStyle *MBStyle(CALayer *l)
{
	MBLayerStyle *s = objc_getAssociatedObject(l, &kLayerStyleKey);
	if (s == nil) { s = [MBLayerStyle new]; objc_setAssociatedObject(l, &kLayerStyleKey, s, OBJC_ASSOCIATION_RETAIN_NONATOMIC); }
	return s;
}
static void MBStyleChanged(MBLayerStyle *s) { UIView *v = s->view; if (v) { [v setNeedsDisplay:YES]; MacboxUIKitScheduleUpdate(); } }
static void MBSetColor(CGColorRef *slot, CGColorRef c) { if (c) CGColorRetain(c); if (*slot) CGColorRelease(*slot); *slot = c; }

@implementation CALayer (MacboxUIKit)
- (CGColorRef)backgroundColor { return MBStyle(self)->background; }
- (void)setBackgroundColor:(CGColorRef)c { MBLayerStyle *s = MBStyle(self); MBSetColor(&s->background, c); MBStyleChanged(s); }
- (CGFloat)cornerRadius { return MBStyle(self)->corner; }
- (void)setCornerRadius:(CGFloat)r { MBLayerStyle *s = MBStyle(self); s->corner = r; MBStyleChanged(s); }
- (BOOL)masksToBounds { return MBStyle(self)->masks; }
- (void)setMasksToBounds:(BOOL)m { MBLayerStyle *s = MBStyle(self); s->masks = m; MBStyleChanged(s); }
- (CGFloat)borderWidth { return MBStyle(self)->border; }
- (void)setBorderWidth:(CGFloat)w { MBLayerStyle *s = MBStyle(self); s->border = w; MBStyleChanged(s); }
- (CGColorRef)borderColor { return MBStyle(self)->borderColor; }
- (void)setBorderColor:(CGColorRef)c { MBLayerStyle *s = MBStyle(self); MBSetColor(&s->borderColor, c); MBStyleChanged(s); }
- (CGColorRef)shadowColor { return MBStyle(self)->shadowColor; }
- (void)setShadowColor:(CGColorRef)c { MBSetColor(&MBStyle(self)->shadowColor, c); }
- (float)shadowOpacity { return MBStyle(self)->shadowOpacity; }
- (void)setShadowOpacity:(float)o { MBStyle(self)->shadowOpacity = o; }
- (CGSize)shadowOffset { return MBStyle(self)->shadowOffset; }
- (void)setShadowOffset:(CGSize)o { MBStyle(self)->shadowOffset = o; }
- (CGFloat)shadowRadius { return MBStyle(self)->shadowRadius; }
- (void)setShadowRadius:(CGFloat)r { MBStyle(self)->shadowRadius = r; }
- (CGPathRef)shadowPath { return MBStyle(self)->shadowPath; }
- (void)setShadowPath:(CGPathRef)p { MBLayerStyle *s = MBStyle(self); if (p) CGPathRetain(p); if (s->shadowPath) CGPathRelease(s->shadowPath); s->shadowPath = p; }
- (NSString *)cornerCurve { return MBStyle(self)->curve ?: @"circular"; }
- (void)setCornerCurve:(NSString *)c { MBStyle(self)->curve = [c copy]; }
- (NSUInteger)maskedCorners { return MBStyle(self)->masked; }
- (void)setMaskedCorners:(NSUInteger)m { MBStyle(self)->masked = m; }
@end

// A UIView that is not layer-backed gets a CALayer that only holds the styling above (AppKit's
// own -layer stays nil inside Cocotron, which keeps drawing views itself).
@interface UIView (MacboxLayer)
@end
@implementation UIView (MacboxLayer)
- (CALayer *)layer
{
	CALayer *l = [super layer];
	if (l) return l;
	l = objc_getAssociatedObject(self, &kViewLayerKey);
	if (l == nil) {
		l = [CALayer new];
		MBStyle(l)->view = self;
		objc_setAssociatedObject(self, &kViewLayerKey, l, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
	}
	return l;
}
@end

UIView *MBLayerOwnerView(CALayer *layer)
{
	MBLayerStyle *s = objc_getAssociatedObject(layer, &kLayerStyleKey);
	return s ? s->view : nil;
}

CGFloat MBLayerCornerRadius(UIView *view, BOOL *masks)
{
	CALayer *l = objc_getAssociatedObject(view, &kViewLayerKey);
	MBLayerStyle *s = l ? objc_getAssociatedObject(l, &kLayerStyleKey) : nil;
	if (masks) *masks = s ? s->masks : NO;
	return s ? s->corner : 0;
}

CGFloat MBDrawViewBackground(UIView *view, UIColor *bg, NSRect dirty)
{
	CALayer *l = objc_getAssociatedObject(view, &kViewLayerKey);
	MBLayerStyle *s = l ? objc_getAssociatedObject(l, &kLayerStyleKey) : nil;
	CGContextRef c = UIGraphicsGetCurrentContext();
	NSRect b = [view bounds];
	if (s == nil || (s->corner <= 0 && s->border <= 0 && s->background == NULL)) {
		// CG source-over, not NSRectFill (a copy): translucent backgrounds must blend
		if (bg) { MBSetFill(c, bg); CGContextFillRect(c, dirty); }
		return 0;
	}
	UIColor *fill = bg ?: (s->background ? [UIColor colorWithCGColor:s->background] : nil);
	if (fill) {
		if (s->corner > 0) MBFillRoundedRect(c, b, s->corner, fill);
		else { MBSetFill(c, fill); CGContextFillRect(c, b); }
	}
	if (s->border > 0) {
		UIColor *bc = s->borderColor ? [UIColor colorWithCGColor:s->borderColor] : [UIColor blackColor];
		MBSetStroke(c, bc);
		CGContextSetLineWidth(c, s->border);
		CGContextBeginPath(c);
		MBAddRoundedRect(c, NSInsetRect(b, s->border / 2, s->border / 2), fmax(0, s->corner - s->border / 2));
		CGContextStrokePath(c);
	}
	return s->corner;
}

@interface MBViewBackgroundHook : NSObject
@end
@implementation MBViewBackgroundHook
+ (void)load
{
	MBSwizzle([UIView class], @selector(drawRect:), imp_implementationWithBlock(^(UIView *v, NSRect dirty) {
		MBDrawViewBackground(v, [v backgroundColor], dirty);
	}));
}
@end
