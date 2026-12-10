// MacboxUIKitTouch.m - compiled INTO UIKit.framework by runtime/uikit/build-uikit.sh.
//
// A single-pointer touch pipeline for Darling's UIKit (darlinghq/darling src/frameworks/UIKit at
// 0f49f030, where UIView is an NSView and nothing receives input):
//
//   X11 ButtonPress/MotionNotify/ButtonRelease -> Cocotron NSEvent (LeftMouseDown/Dragged/Up)
//   -> -[UIView mouseDown:] (this file) -> UIKit hit test (-hitTest:withEvent:, honouring
//      hidden / alpha / userInteractionEnabled) from the UIWindow
//   -> one UITouch: Began, Moved..., Ended (or Cancelled) delivered to the hit view's
//      -touchesBegan/Moved/Ended/Cancelled:withEvent:
//   -> default implementations forward along the UIKit responder chain
//      (view -> owning view controller -> superview ... -> UIWindow -> UIApplication -> delegate)
//   -> UIControl tracks the touch and sends control events (TouchDown, TouchDownRepeat,
//      TouchDragInside/Outside/Enter/Exit, TouchUpInside/Outside, TouchCancel,
//      PrimaryActionTriggered for buttons), and UIScrollView pans its contentOffset.
//
// The mouse-down handler runs a tracking loop (-nextEventMatchingMask: for dragged/up events), as
// AppKit controls do, so a touch stays with the view it began in wherever the pointer goes, even
// outside the window. Mouse-wheel events scroll the innermost UIScrollView under the pointer.
// Semantics follow Apple's public UIResponder/UITouch/UIEvent/UIControl/UIScrollView docs. Only
// methods the upstream classes do not define are added (checked against 0f49f030 sources).
#import <UIKit/UIKit.h>
#import <UIKit/UITouch.h>
#import <UIKit/UIEvent.h>
#import <UIKit/UIControlTracking.h>
#import <UIKit/UIScrollView.h>
#import <AppKit/NSApplication.h>
#import <AppKit/NSEvent.h>
#import <AppKit/NSWindow.h>
#import <Foundation/NSDate.h>
#import <objc/runtime.h>
#import <objc/message.h>
#include <math.h>
#include <stdlib.h>
#include <stdio.h>
#import "UIKitPrivate.h"
#import "MacboxUIKitInternal.h"
#import <UIKit/UIGestureRecognizer.h>

// Wakes the tracking loop every 50 ms (see -mouseDown:).
@interface MBTrackingTicker : NSObject
@end
@implementation MBTrackingTicker
+ (void)tick:(NSTimer *)t {}
@end

static BOOL MBTrace(void)
{
	static int on = -1;
	if (on < 0) on = getenv("MACBOX_UIKIT_TRACE_TOUCHES") != NULL;
	return on;
}

// ---------------------------------------------------------------------------------------------
@interface UITouch () {
@public
	NSTimeInterval _timestamp;
	UITouchPhase _phase;
	NSUInteger _tapCount;
	UIView *_view;
	UIWindow *_window;
	NSPoint _loc;     // in the hosting NSWindow's base coordinates
	NSPoint _prevLoc;
}
@end

@implementation UITouch
- (NSTimeInterval)timestamp { return _timestamp; }
- (UITouchPhase)phase { return _phase; }
- (NSUInteger)tapCount { return _tapCount; }
- (UITouchType)type { return UITouchTypeDirect; }
- (CGFloat)majorRadius { return 20; }
- (CGFloat)force { return 0; }
- (CGFloat)maximumPossibleForce { return 0; }
- (UIView *)view { return _view; }
- (UIWindow *)window { return _window; }
static CGPoint MBLocation(UITouch *t, NSPoint p, UIView *view)
{
	if (view == nil) view = t->_window;
	if (view == nil) return p;
	return [view convertPoint:p fromView:nil];
}
- (CGPoint)locationInView:(UIView *)view { return MBLocation(self, _loc, view); }
- (CGPoint)previousLocationInView:(UIView *)view { return MBLocation(self, _prevLoc, view); }
- (NSString *)description
{
	static const char *names[] = {"began", "moved", "stationary", "ended", "cancelled"};
	CGPoint p = [self locationInView:nil];
	return [NSString stringWithFormat:@"<UITouch %s (%.1f,%.1f) taps=%lu view=%s>", names[_phase < 5 ? _phase : 2],
		p.x, p.y, (unsigned long)_tapCount, _view ? object_getClassName(_view) : "nil"];
}
@end

// ---------------------------------------------------------------------------------------------
@interface UIEvent () {
@public
	NSTimeInterval _timestamp;
	NSSet *_touches;
	UIEventType _type;
}
@end

@implementation UIEvent
- (UIEventType)type { return _type; }
- (UIEventSubtype)subtype { return UIEventSubtypeNone; }
- (NSTimeInterval)timestamp { return _timestamp; }
- (NSSet *)allTouches { return _touches ?: [NSSet set]; }
- (NSSet *)touchesForView:(UIView *)view
{
	NSMutableSet *s = [NSMutableSet set];
	for (UITouch *t in _touches) if (t->_view == view) [s addObject:t];
	return s;
}
- (NSSet *)touchesForWindow:(UIWindow *)window
{
	NSMutableSet *s = [NSMutableSet set];
	for (UITouch *t in _touches) if (t->_window == window) [s addObject:t];
	return s;
}
@end

// ---------------------------------------------------------------------------------------------
// The UIKit responder chain used for touch forwarding: view -> its view controller (any
// controller's root view, MacboxUIKitViewController.m records the owner) -> the controller's
// view's superview (or parent / presenting controller) -> ... -> UIWindow -> UIApplication ->
// app delegate.
static id MBNextResponder(id r)
{
	if ([r isKindOfClass:[UIView class]]) {
		UIViewController *vc = MBOwnerViewController(r);
		if (vc != nil) return vc;
		if ([r isKindOfClass:[UIWindow class]]) return [UIApplication sharedApplication];
		NSView *sup = [(UIView *)r superview];
		return [sup isKindOfClass:[UIView class]] ? sup : nil;
	}
	if ([r isKindOfClass:[UIViewController class]]) {
		UIViewController *vc = r;
		NSView *sup = [vc isViewLoaded] ? [[vc view] superview] : nil;
		if ([sup isKindOfClass:[UIView class]]) return sup;
		return [vc parentViewController] ?: [vc presentingViewController];
	}
	if ([r isKindOfClass:[UIApplication class]]) {
		id d = [(UIApplication *)r delegate];
		return [d isKindOfClass:[UIResponder class]] ? d : nil;
	}
	if ([r isKindOfClass:[UIResponder class]]) return [(UIResponder *)r nextResponder];
	return nil;
}

#define MB_FORWARD(sel) \
	- (void)sel:(NSSet *)touches withEvent:(UIEvent *)event \
	{ \
		id next = MBNextResponder(self); \
		if (MBTrace()) fprintf(stderr, "[uikit-touch] %s %s -> %s\n", #sel, object_getClassName(self), next ? object_getClassName(next) : "nil"); \
		if ([next respondsToSelector:_cmd]) [next sel:touches withEvent:event]; \
	}

@implementation UIResponder (MacboxTouches)
MB_FORWARD(touchesBegan)
MB_FORWARD(touchesMoved)
MB_FORWARD(touchesEnded)
MB_FORWARD(touchesCancelled)
@end

// ---------------------------------------------------------------------------------------------
static char kUserInteractionKey, kMultiTouchKey;

static UIScrollView *MBEnclosingScrollView(UIView *v)
{
	for (NSView *p = [v superview]; p != nil; p = [p superview])
		if ([p isKindOfClass:[UIScrollView class]] && [(UIScrollView *)p isScrollEnabled]) return (UIScrollView *)p;
	return nil;
}

static UIView *MBRootView(NSView *v)
{
	UIView *root = nil;
	for (NSView *p = v; p != nil; p = [p superview]) if ([p isKindOfClass:[UIView class]]) root = (UIView *)p;
	return root;
}

@implementation UIView (MacboxTouches)

- (BOOL)isUserInteractionEnabled
{
	NSNumber *n = objc_getAssociatedObject(self, &kUserInteractionKey);
	if (n != nil) return [n boolValue];
	return ![self isKindOfClass:[UILabel class]]; // UIKit: labels default to NO (UIImageView sets NO in its init)
}
- (void)setUserInteractionEnabled:(BOOL)enabled
{
	objc_setAssociatedObject(self, &kUserInteractionKey, @(enabled), OBJC_ASSOCIATION_RETAIN_NONATOMIC);
}
- (BOOL)isMultipleTouchEnabled { return [objc_getAssociatedObject(self, &kMultiTouchKey) boolValue]; }
- (void)setMultipleTouchEnabled:(BOOL)enabled
{
	objc_setAssociatedObject(self, &kMultiTouchKey, @(enabled), OBJC_ASSOCIATION_RETAIN_NONATOMIC);
}

- (BOOL)pointInside:(CGPoint)point withEvent:(UIEvent *)event
{
	return NSPointInRect(point, [self bounds]);
}

- (UIView *)hitTest:(CGPoint)point withEvent:(UIEvent *)event
{
	if ([self isHidden] || ![self isUserInteractionEnabled] || [self alphaValue] < 0.01) return nil;
	if (![self pointInside:point withEvent:event]) return nil;
	NSArray *subs = [self subviews];
	for (NSInteger i = (NSInteger)[subs count] - 1; i >= 0; i--) {
		NSView *sub = subs[i];
		if (![sub isKindOfClass:[UIView class]]) continue;
		CGPoint p = [sub convertPoint:point fromView:self];
		UIView *hit = [(UIView *)sub hitTest:p withEvent:event];
		if (hit != nil) return hit;
	}
	return self;
}

MB_FORWARD(touchesBegan)
MB_FORWARD(touchesMoved)
MB_FORWARD(touchesEnded)
MB_FORWARD(touchesCancelled)

- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }

static void MBDisplay(UIView *root)
{
	MacboxUIKitUpdateNow(root); // layout pass + constraint solve + display (MacboxUIKitView.m)
}


static void MBSend(SEL sel, UITouch *t, UIEvent *ev)
{
	ev->_timestamp = t->_timestamp;
	if (MBTrace()) fprintf(stderr, "[uikit-touch] deliver %s %s\n", sel_getName(sel), [[t description] UTF8String]);
	((void (*)(id, SEL, NSSet *, UIEvent *))objc_msgSend)(t->_view, sel, ev->_touches, ev);
}

- (void)mouseDown:(NSEvent *)down
{
	UIView *root = MBRootView(self);
	if (root == nil) return;
	UITouch *t = [[UITouch alloc] init];
	UIEvent *ev = [[UIEvent alloc] init];
	ev->_type = UIEventTypeTouches;
	ev->_touches = [NSSet setWithObject:t];
	t->_window = [root isKindOfClass:[UIWindow class]] ? (UIWindow *)root : nil;
	t->_loc = t->_prevLoc = [down locationInWindow];
	t->_timestamp = [down timestamp];
	t->_tapCount = [down clickCount] > 0 ? (NSUInteger)[down clickCount] : 1;
	CGPoint p = [root convertPoint:t->_loc fromView:nil];
	UIView *hit = [root hitTest:p withEvent:ev];
	if (hit == nil) return;
	t->_view = hit;
	t->_phase = UITouchPhaseBegan;
	NSPoint start = t->_loc;
	UIScrollView *scroller = [hit isKindOfClass:[UIControl class]] ? MBEnclosingScrollView(hit) : nil;
	// Gesture recognizers on the hit view and its ancestors see each phase before the view; once
	// one takes the touch (cancelsTouchesInView), the view gets touchesCancelled (MacboxUIKitGestures.m).
	NSArray *grs = MBGestureRecognizersForTouch(hit, t, ev);
	BOOL viewCancelled = NO;
	MBGestureDeliver(grs, UITouchPhaseBegan, ev->_touches, ev);
	if (MBGestureCancelsView(grs)) viewCancelled = YES;
	else MBSend(@selector(touchesBegan:withEvent:), t, ev);
	MBDisplay(root);
	// nextEventMatchingMask:untilDate: only notices its deadline when the run loop wakes up, so a
	// tracking-mode timer wakes it every 50 ms (long press needs time to pass with no events).
	NSTimer *ticker = [NSTimer timerWithTimeInterval:0.05 target:[MBTrackingTicker class] selector:@selector(tick:) userInfo:nil repeats:YES];
	[[NSRunLoop currentRunLoop] addTimer:ticker forMode:NSEventTrackingRunLoopMode];

	// Without recognizers nothing needs the 50 ms ticks: wait with no deadline. (Every finite
	// deadline makes CoreFoundation create and cancel a dispatch timer source per wait; Darling's
	// CF has a race in that cancel path, __CFRunLoopTimeoutCancel, that crashed long drags.)
	NSDate *forever = [NSDate distantFuture];
	for (;;) {
		NSEvent *e = [NSApp nextEventMatchingMask:(NSLeftMouseDraggedMask | NSLeftMouseUpMask)
		                                untilDate:[grs count] ? [NSDate dateWithTimeIntervalSinceNow:0.05] : forever
		                                   inMode:NSEventTrackingRunLoopMode
		                                  dequeue:YES];
		if (e == nil) {
			if ([grs count] == 0) continue;
			MBGestureTick(grs, [NSDate timeIntervalSinceReferenceDate]);
			if (!viewCancelled && MBGestureCancelsView(grs)) {
				viewCancelled = YES;
				t->_phase = UITouchPhaseCancelled;
				MBSend(@selector(touchesCancelled:withEvent:), t, ev);
			}
			MBDisplay(root);
			continue;
		}
		t->_prevLoc = t->_loc;
		t->_loc = [e locationInWindow];
		t->_timestamp = [e timestamp];
		if ([e type] == NSLeftMouseDragged) {
			if (NSEqualPoints(t->_loc, t->_prevLoc)) continue;
			// canCancelContentTouches: a control inside a scroll view loses the touch to the
			// scroll view once the pointer has travelled more than 10 points.
			if (!viewCancelled && scroller != nil && [scroller canCancelContentTouches] &&
			    hypot(t->_loc.x - start.x, t->_loc.y - start.y) > 10) {
				t->_phase = UITouchPhaseCancelled;
				MBSend(@selector(touchesCancelled:withEvent:), t, ev);
				NSPoint cur = t->_loc;
				t->_view = scroller;
				t->_phase = UITouchPhaseBegan;
				t->_loc = t->_prevLoc = start;
				MBSend(@selector(touchesBegan:withEvent:), t, ev);
				t->_loc = cur;
				scroller = nil;
			}
			t->_phase = UITouchPhaseMoved;
			MBGestureDeliver(grs, UITouchPhaseMoved, ev->_touches, ev);
			if (!viewCancelled) {
				if (MBGestureCancelsView(grs)) {
					viewCancelled = YES;
					t->_phase = UITouchPhaseCancelled;
					MBSend(@selector(touchesCancelled:withEvent:), t, ev);
				} else MBSend(@selector(touchesMoved:withEvent:), t, ev);
			}
			MBDisplay(root);
		} else {
			t->_phase = UITouchPhaseEnded;
			MBGestureDeliver(grs, UITouchPhaseEnded, ev->_touches, ev);
			if (!viewCancelled) {
				if (MBGestureCancelsView(grs)) {
					t->_phase = UITouchPhaseCancelled;
					MBSend(@selector(touchesCancelled:withEvent:), t, ev);
				} else MBSend(@selector(touchesEnded:withEvent:), t, ev);
			}
			break;
		}
	}
	[ticker invalidate];
	MBGestureTouchSequenceEnded(grs);
	MBDisplay(root);
}

- (void)scrollWheel:(NSEvent *)event
{
	UIView *root = MBRootView(self);
	if (root == nil) return;
	CGPoint p = [root convertPoint:[event locationInWindow] fromView:nil];
	UIView *hit = [root hitTest:p withEvent:nil];
	UIScrollView *sv = [hit isKindOfClass:[UIScrollView class]] && [(UIScrollView *)hit isScrollEnabled] ? (UIScrollView *)hit : MBEnclosingScrollView(hit);
	if (sv == nil) return;
	if (([event modifierFlags] & NSControlKeyMask) && [sv maximumZoomScale] > [sv minimumZoomScale]) {
		// control + wheel zooms about the pointer (there is no second pointer for a pinch)
		UIView *zv = [(id)[sv delegate] respondsToSelector:@selector(viewForZoomingInScrollView:)] ? [(id)[sv delegate] viewForZoomingInScrollView:sv] : nil;
		if (zv) {
			CGPoint a = [zv convertPoint:[event locationInWindow] fromView:nil];
			[sv performSelector:@selector(macbox_zoomWheel:) withObject:@[@([sv zoomScale] * pow(1.25, [event deltaY])), [NSValue valueWithPoint:a]]];
			MBDisplay(root);
			return;
		}
	}
	// X11 wheel buttons arrive as deltaY = +-1 per notch (Cocotron); one notch scrolls 40 points.
	CGPoint o = [sv contentOffset];
	o.y -= [event deltaY] * 40;
	o.x -= [event deltaX] * 40;
	[sv performSelector:@selector(macbox_setClampedOffset:) withObject:[NSValue valueWithPoint:o]];
	MBDisplay(root);
}

@end

// ---------------------------------------------------------------------------------------------
static char kTrackingKey, kInsideKey;

@implementation UIControl (MacboxTracking)

- (BOOL)isTracking { return [objc_getAssociatedObject(self, &kTrackingKey) boolValue]; }
- (BOOL)isTouchInside { return [objc_getAssociatedObject(self, &kInsideKey) boolValue]; }
static void MBSetFlag(id o, const void *key, BOOL v) { objc_setAssociatedObject(o, key, @(v), OBJC_ASSOCIATION_RETAIN_NONATOMIC); }

- (BOOL)beginTrackingWithTouch:(UITouch *)touch withEvent:(UIEvent *)event { return YES; }
- (BOOL)continueTrackingWithTouch:(UITouch *)touch withEvent:(UIEvent *)event { return YES; }
- (void)endTrackingWithTouch:(UITouch *)touch withEvent:(UIEvent *)event {}
- (void)cancelTrackingWithEvent:(UIEvent *)event {}

static void MBHighlight(UIControl *c, BOOL on)
{
	if ([c isHighlighted] == on) return;
	[c setHighlighted:on];
	[c setNeedsDisplay:YES];
}

- (void)touchesBegan:(NSSet *)touches withEvent:(UIEvent *)event
{
	if (![self isEnabled]) return;
	UITouch *t = [touches anyObject];
	MBSetFlag(self, &kInsideKey, YES);
	if (![self beginTrackingWithTouch:t withEvent:event]) return;
	MBSetFlag(self, &kTrackingKey, YES);
	MBHighlight(self, YES);
	UIControlEvents ev = UIControlEventTouchDown;
	if ([t tapCount] > 1) ev |= UIControlEventTouchDownRepeat;
	[self sendActionsForControlEvents:ev];
}

- (void)touchesMoved:(NSSet *)touches withEvent:(UIEvent *)event
{
	if (![self isTracking]) return;
	UITouch *t = [touches anyObject];
	BOOL was = [self isTouchInside];
	BOOL inside = [self pointInside:[t locationInView:self] withEvent:event];
	MBSetFlag(self, &kInsideKey, inside);
	MBHighlight(self, inside);
	if (![self continueTrackingWithTouch:t withEvent:event]) {
		MBSetFlag(self, &kTrackingKey, NO);
		return;
	}
	UIControlEvents ev = inside ? UIControlEventTouchDragInside : UIControlEventTouchDragOutside;
	if (inside != was) ev |= inside ? UIControlEventTouchDragEnter : UIControlEventTouchDragExit;
	[self sendActionsForControlEvents:ev];
}

- (void)touchesEnded:(NSSet *)touches withEvent:(UIEvent *)event
{
	if (![self isTracking]) { MBHighlight(self, NO); return; }
	UITouch *t = [touches anyObject];
	BOOL inside = [self pointInside:[t locationInView:self] withEvent:event];
	MBSetFlag(self, &kTrackingKey, NO);
	MBSetFlag(self, &kInsideKey, inside);
	[self endTrackingWithTouch:t withEvent:event];
	MBHighlight(self, NO);
	UIControlEvents ev = inside ? UIControlEventTouchUpInside : UIControlEventTouchUpOutside;
	if (inside && [self isKindOfClass:[UIButton class]]) ev |= UIControlEventPrimaryActionTriggered;
	[self sendActionsForControlEvents:ev];
}

- (void)touchesCancelled:(NSSet *)touches withEvent:(UIEvent *)event
{
	BOOL tracking = [self isTracking];
	MBSetFlag(self, &kTrackingKey, NO);
	MBSetFlag(self, &kInsideKey, NO);
	MBHighlight(self, NO);
	if (!tracking) return;
	[self cancelTrackingWithEvent:event];
	[self sendActionsForControlEvents:UIControlEventTouchCancel];
}

@end

// ---------------------------------------------------------------------------------------------
// UIScrollView. contentOffset is bounds.origin. Insets: contentInset plus, with the automatic
// adjustment behaviour, the part of the safe area the scroll view covers (adjustedContentInset);
// offsets are clamped to [-inset, contentSize - bounds + inset]. Animated offsets and paging snaps
// run on the animation engine's display link. Zoom: the delegate's viewForZoomingInScrollView:
// gets frame = scale x its unzoomed size with its bounds kept (so NSView draws it scaled);
// pinch needs two pointers, so zoom is programmatic (zoomScale, zoomToRect:) or control + wheel.
// A refreshControl is revealed by pulling down past the top (rubber band); releasing 60 points
// past it starts refreshing.
@class UIRefreshControl;
@interface UIRefreshControl (MacboxScroll)
- (void)macbox_attachTo:(UIScrollView *)sv;
- (void)macbox_pullFraction:(CGFloat)f;
- (void)macbox_userTriggered;
@end
static const CGFloat kRefreshHeight = 60;

@implementation UIScrollView {
	CGSize _contentSize;
	UIEdgeInsets _contentInset, _adjusted;
	NSInteger _adjustBehavior;
	BOOL _adjustedOnce;
	__weak id<UIScrollViewDelegate> _delegate;
	BOOL _scrollDisabled, _paging, _bounces, _bounceV, _bounceH, _hideV, _hideH, _noCancel, _noDelay;
	BOOL _tracking, _dragging, _decelerating, _zoomBouncesOff, _zooming;
	CGPoint _dragStartOffset;
	NSPoint _dragStartLoc;
	NSTimeInterval _lastTime;
	CGPoint _velocity; // points per second, in content coordinates
	CGFloat _minZoom, _maxZoom, _zoom;
	CGSize _unzoomedSize;
	__weak UIView *_zoomView;
	UIRefreshControl *_refresh;
	CGFloat _refreshInset;
	NSValue *_pendingCenter;
}

- (instancetype)initWithFrame:(CGRect)frame
{
	self = [super initWithFrame:frame];
	if (self != nil) { _bounces = YES; _minZoom = _maxZoom = _zoom = 1; }
	return self;
}

- (CGPoint)contentOffset { return [self bounds].origin; }
- (void)setContentOffset:(CGPoint)offset
{
	if (NSEqualPoints(offset, [self bounds].origin)) return;
	[self setBoundsOrigin:offset];
	[self setNeedsDisplay:YES];
	[_refresh macbox_pullFraction:[self macbox_pullDistance] / kRefreshHeight];
	id d = _delegate;
	if ([d respondsToSelector:@selector(scrollViewDidScroll:)]) [d scrollViewDidScroll:self];
}
- (void)macbox_animateOffsetTo:(CGPoint)target duration:(NSTimeInterval)dur done:(void (^)(void))done
{
	CGPoint from = [self contentOffset];
	__weak UIScrollView *me = self;
	MBAnimateCustom(self, @"contentOffset", dur, YES, ^(double p) {
		[me setContentOffset:CGPointMake(from.x + (target.x - from.x) * p, from.y + (target.y - from.y) * p)];
		MacboxUIKitUpdateNow(me);
	}, ^(BOOL finished) { if (finished && done) done(); });
}
- (void)setContentOffset:(CGPoint)offset animated:(BOOL)animated
{
	if (!animated || !MBAnimationsAllowed() || NSEqualPoints(offset, [self contentOffset])) {
		MBAnimCancelCustom(self, @"contentOffset");
		[self setContentOffset:offset];
		id d = _delegate;
		if (animated && [d respondsToSelector:@selector(scrollViewDidEndScrollingAnimation:)]) [d scrollViewDidEndScrollingAnimation:self];
		return;
	}
	__weak UIScrollView *me = self;
	[self macbox_animateOffsetTo:offset duration:0.3 done:^{
		id d = me.delegate;
		if ([d respondsToSelector:@selector(scrollViewDidEndScrollingAnimation:)]) [d scrollViewDidEndScrollingAnimation:me];
	}];
}

// --- insets -----------------------------------------------------------------------------------
- (UIEdgeInsets)adjustedContentInset { return _adjusted; }
- (NSInteger)contentInsetAdjustmentBehavior { return _adjustBehavior; }
- (void)setContentInsetAdjustmentBehavior:(NSInteger)b { _adjustBehavior = b; [self macbox_updateAdjustedInsets]; }
- (void)macbox_updateAdjustedInsets
{
	UIEdgeInsets a = _contentInset;
	if (_adjustBehavior != 2 /* Never */) {
		UIEdgeInsets safe = MBSafeAreaInsets(self);
		a.top += safe.top; a.bottom += safe.bottom;
		if (_adjustBehavior == 3 /* Always */ || _contentSize.width > [self bounds].size.width) { a.left += safe.left; a.right += safe.right; }
	}
	a.top += _refreshInset;
	if (UIEdgeInsetsEqualToEdgeInsets(a, _adjusted) && _adjustedOnce) return;
	UIEdgeInsets old = _adjusted;
	_adjusted = a;
	// an offset resting at the old top keeps resting at the new top
	CGPoint o = [self contentOffset];
	if (!_adjustedOnce || (fabs(o.y + old.top) < 0.5 && !_tracking)) { o.y = -a.top; }
	if (!_adjustedOnce || fabs(o.x + old.left) < 0.5) o.x = -a.left;
	_adjustedOnce = YES;
	if (!NSEqualPoints(o, [self contentOffset])) [self setContentOffset:o];
}
- (CGPoint)macbox_minOffset { return CGPointMake(-_adjusted.left + 0.0, -_adjusted.top + 0.0); } // + 0.0: no -0
- (CGPoint)macbox_maxOffset
{
	CGSize b = [self bounds].size;
	CGPoint mn = [self macbox_minOffset];
	return CGPointMake(fmax(mn.x, _contentSize.width - b.width + _adjusted.right), fmax(mn.y, _contentSize.height - b.height + _adjusted.bottom));
}
- (CGFloat)macbox_pullDistance { return fmax(0, -_adjusted.top + _refreshInset - [self contentOffset].y); }
- (void)macbox_setClampedOffset:(NSValue *)v
{
	CGPoint o = [v pointValue], m = [self macbox_maxOffset], mn = [self macbox_minOffset];
	o.x = fmin(fmax(o.x, mn.x), m.x);
	o.y = fmin(fmax(o.y, mn.y), m.y);
	[self setContentOffset:o];
}
- (void)scrollRectToVisible:(CGRect)rect animated:(BOOL)animated
{
	CGRect b = [self bounds];
	CGPoint o = b.origin;
	if (CGRectGetMaxY(rect) > CGRectGetMaxY(b) - _adjusted.bottom) o.y = CGRectGetMaxY(rect) - b.size.height + _adjusted.bottom;
	if (rect.origin.y < o.y + _adjusted.top) o.y = rect.origin.y - _adjusted.top;
	if (CGRectGetMaxX(rect) > CGRectGetMaxX(b)) o.x = CGRectGetMaxX(rect) - b.size.width;
	if (rect.origin.x < o.x) o.x = rect.origin.x;
	CGPoint m = [self macbox_maxOffset], mn = [self macbox_minOffset];
	o.x = fmin(fmax(o.x, mn.x), m.x);
	o.y = fmin(fmax(o.y, mn.y), m.y);
	[self setContentOffset:o animated:animated];
}

- (CGSize)contentSize { return _contentSize; }
- (void)setContentSize:(CGSize)s { _contentSize = s; }
- (UIEdgeInsets)contentInset { return _contentInset; }
- (void)setContentInset:(UIEdgeInsets)i { _contentInset = i; [self macbox_updateAdjustedInsets]; }
- (id<UIScrollViewDelegate>)delegate { return _delegate; }
- (void)setDelegate:(id<UIScrollViewDelegate>)d { _delegate = d; }
- (BOOL)isScrollEnabled { return !_scrollDisabled; }
- (void)setScrollEnabled:(BOOL)v { _scrollDisabled = !v; }
- (BOOL)isPagingEnabled { return _paging; }
- (void)setPagingEnabled:(BOOL)v { _paging = v; }
- (BOOL)bounces { return _bounces; }
- (void)setBounces:(BOOL)v { _bounces = v; }
- (BOOL)alwaysBounceVertical { return _bounceV; }
- (void)setAlwaysBounceVertical:(BOOL)v { _bounceV = v; }
- (BOOL)alwaysBounceHorizontal { return _bounceH; }
- (void)setAlwaysBounceHorizontal:(BOOL)v { _bounceH = v; }
- (BOOL)showsVerticalScrollIndicator { return !_hideV; }
- (void)setShowsVerticalScrollIndicator:(BOOL)v { _hideV = !v; }
- (BOOL)showsHorizontalScrollIndicator { return !_hideH; }
- (void)setShowsHorizontalScrollIndicator:(BOOL)v { _hideH = !v; }
- (BOOL)canCancelContentTouches { return !_noCancel; }
- (void)setCanCancelContentTouches:(BOOL)v { _noCancel = !v; }
- (BOOL)delaysContentTouches { return !_noDelay; }
- (void)setDelaysContentTouches:(BOOL)v { _noDelay = !v; }
- (BOOL)isTracking { return _tracking; }
- (BOOL)isDragging { return _dragging; }
- (BOOL)isDecelerating { return _decelerating; }

// --- zoom -------------------------------------------------------------------------------------
- (CGFloat)minimumZoomScale { return _minZoom; }
- (void)setMinimumZoomScale:(CGFloat)v { _minZoom = v; }
- (CGFloat)maximumZoomScale { return _maxZoom; }
- (void)setMaximumZoomScale:(CGFloat)v { _maxZoom = v; }
- (BOOL)bouncesZoom { return !_zoomBouncesOff; }
- (void)setBouncesZoom:(BOOL)v { _zoomBouncesOff = !v; }
- (BOOL)isZooming { return _zooming; }
- (BOOL)isZoomBouncing { return NO; }
- (CGFloat)zoomScale { return _zoom; }
- (UIView *)macbox_zoomView
{
	id d = _delegate;
	UIView *v = [d respondsToSelector:@selector(viewForZoomingInScrollView:)] ? [d viewForZoomingInScrollView:self] : nil;
	if (v != _zoomView) { _zoomView = v; _unzoomedSize = v ? [v bounds].size : CGSizeZero; }
	return v;
}
- (void)macbox_applyZoom:(CGFloat)scale anchor:(CGPoint)anchorInView
{
	UIView *v = [self macbox_zoomView];
	if (v == nil) return;
	CGFloat old = _zoom;
	_zoom = scale;
	NSRect f = [v frame];
	// the point under the anchor stays put
	CGPoint inContent = CGPointMake(f.origin.x + anchorInView.x * old, f.origin.y + anchorInView.y * old);
	CGPoint onScreen = CGPointMake(inContent.x - [self contentOffset].x, inContent.y - [self contentOffset].y);
	[v setFrame:NSMakeRect(f.origin.x, f.origin.y, _unzoomedSize.width * scale, _unzoomedSize.height * scale)];
	[v setBoundsSize:NSMakeSize(_unzoomedSize.width, _unzoomedSize.height)];
	[v setNeedsDisplay:YES];
	_contentSize = CGSizeMake(_unzoomedSize.width * scale + f.origin.x, _unzoomedSize.height * scale + f.origin.y);
	CGPoint o = CGPointMake(f.origin.x + anchorInView.x * scale - onScreen.x, f.origin.y + anchorInView.y * scale - onScreen.y);
	[self macbox_setClampedOffset:[NSValue valueWithPoint:o]];
	[self setNeedsDisplay:YES];
	id d = _delegate;
	if ([d respondsToSelector:@selector(scrollViewDidZoom:)]) [d scrollViewDidZoom:self];
}
- (void)macbox_zoomTo:(CGFloat)scale anchor:(CGPoint)a animated:(BOOL)animated
{
	UIView *v = [self macbox_zoomView];
	if (v == nil) return;
	scale = fmin(fmax(scale, _minZoom), _maxZoom);
	if (fabs(scale - _zoom) < 1e-6) return;
	id d = _delegate;
	if ([d respondsToSelector:@selector(scrollViewWillBeginZooming:withView:)]) [d scrollViewWillBeginZooming:self withView:v];
	_zooming = YES;
	__weak UIScrollView *me = self;
	void (^end)(void) = ^{
		UIScrollView *s = me;
		if (!s) return;
		[s macbox_centreZoomRect];
		s->_zooming = NO;
		id dd = s->_delegate;
		if ([dd respondsToSelector:@selector(scrollViewDidEndZooming:withView:atScale:)]) [dd scrollViewDidEndZooming:s withView:v atScale:s->_zoom];
	};
	if (!animated || !MBAnimationsAllowed()) { [self macbox_applyZoom:scale anchor:a]; end(); return; }
	CGFloat from = _zoom;
	MBAnimateCustom(self, @"zoom", 0.3, YES, ^(double p) {
		[me macbox_applyZoom:from + (scale - from) * p anchor:a];
		MacboxUIKitUpdateNow(me);
	}, ^(BOOL finished) { end(); });
}
- (void)setZoomScale:(CGFloat)s { [self setZoomScale:s animated:NO]; }
- (void)macbox_zoomWheel:(NSArray *)a { [self macbox_zoomTo:[a[0] doubleValue] anchor:[a[1] pointValue] animated:NO]; }
- (void)setZoomScale:(CGFloat)s animated:(BOOL)animated
{
	UIView *v = [self macbox_zoomView];
	CGPoint c = v ? CGPointMake(_unzoomedSize.width / 2, _unzoomedSize.height / 2) : CGPointZero;
	[self macbox_zoomTo:s anchor:c animated:animated];
}
- (void)zoomToRect:(CGRect)rect animated:(BOOL)animated
{
	UIView *v = [self macbox_zoomView];
	if (v == nil || rect.size.width <= 0 || rect.size.height <= 0) return;
	CGSize b = [self bounds].size;
	CGFloat scale = fmin(fmax(fmin(b.width / rect.size.width, b.height / rect.size.height), _minZoom), _maxZoom);
	// zoom about the rectangle's centre, then centre it (before the end-of-zoom callback)
	_pendingCenter = [NSValue valueWithPoint:NSMakePoint(CGRectGetMidX(rect), CGRectGetMidY(rect))];
	[self macbox_zoomTo:scale anchor:CGPointMake(CGRectGetMidX(rect), CGRectGetMidY(rect)) animated:animated];
}
- (void)macbox_centreZoomRect
{
	if (_pendingCenter == nil) return;
	UIView *v = [self macbox_zoomView];
	NSPoint c = [_pendingCenter pointValue];
	_pendingCenter = nil;
	NSRect f = [v frame];
	CGSize b = [self bounds].size;
	CGPoint o = CGPointMake(f.origin.x + c.x * _zoom - b.width / 2, f.origin.y + c.y * _zoom - b.height / 2);
	[self macbox_setClampedOffset:[NSValue valueWithPoint:o]];
}

// --- refresh control --------------------------------------------------------------------------
- (UIRefreshControl *)refreshControl { return _refresh; }
- (void)setRefreshControl:(UIRefreshControl *)r
{
	if (_refresh == r) return;
	[(UIView *)_refresh removeFromSuperview];
	_refresh = r;
	if (r) [r macbox_attachTo:self];
}
- (void)macbox_setRefreshInset:(CGFloat)inset animated:(BOOL)animated
{
	_refreshInset = inset;
	CGFloat oldTop = _adjusted.top;
	_adjustedOnce = YES;
	UIEdgeInsets a = _contentInset;
	if (_adjustBehavior != 2) { UIEdgeInsets safe = MBSafeAreaInsets(self); a.top += safe.top; a.bottom += safe.bottom; }
	a.top += inset;
	_adjusted = a;
	CGPoint o = [self contentOffset];
	if (o.y < -a.top || inset > 0 || fabs(o.y + oldTop) < 0.5) {
		CGPoint t = CGPointMake(o.x, inset > 0 && o.y < -a.top ? -a.top : (o.y < -a.top || fabs(o.y + oldTop) < 0.5 ? -a.top : o.y));
		if (animated) [self setContentOffset:t animated:YES]; else [self setContentOffset:t];
	}
}

// --- touches ----------------------------------------------------------------------------------
- (void)touchesBegan:(NSSet *)touches withEvent:(UIEvent *)event
{
	if (_scrollDisabled) { [super touchesBegan:touches withEvent:event]; return; }
	MBAnimCancelCustom(self, @"contentOffset");
	UITouch *t = [touches anyObject];
	_tracking = YES;
	_dragging = NO;
	_dragStartOffset = [self contentOffset];
	_dragStartLoc = t->_loc;
	_lastTime = [t timestamp];
	_velocity = CGPointZero;
}

- (void)touchesMoved:(NSSet *)touches withEvent:(UIEvent *)event
{
	if (!_tracking) { [super touchesMoved:touches withEvent:event]; return; }
	UITouch *t = [touches anyObject];
	if (!_dragging) {
		_dragging = YES;
		id d = _delegate;
		if ([d respondsToSelector:@selector(scrollViewWillBeginDragging:)]) [d scrollViewWillBeginDragging:self];
	}
	// Window base coordinates have y up; content offsets have y down (the view is flipped).
	CGFloat dx = t->_loc.x - _dragStartLoc.x, dy = -(t->_loc.y - _dragStartLoc.y);
	CGPoint m = [self macbox_maxOffset], mn = [self macbox_minOffset];
	CGPoint o = CGPointMake(_dragStartOffset.x - dx, _dragStartOffset.y - dy);
	if (m.x <= mn.x && !_bounceH) o.x = _dragStartOffset.x;
	if (m.y <= mn.y && !_bounceV && _refresh == nil) o.y = _dragStartOffset.y;
	CGPoint before = [self contentOffset];
	if (_refresh != nil && o.y < mn.y) {
		// rubber band past the top: half the finger's travel, at most 150 points
		CGFloat over = fmin((mn.y - o.y) / 2, 150);
		o.x = fmin(fmax(o.x, mn.x), m.x);
		[self setContentOffset:CGPointMake(o.x, mn.y - over)];
	} else [self macbox_setClampedOffset:[NSValue valueWithPoint:o]];
	NSTimeInterval dtime = [t timestamp] - _lastTime;
	if (dtime > 0.0005) {
		CGPoint after = [self contentOffset];
		_velocity = CGPointMake((after.x - before.x) / dtime, (after.y - before.y) / dtime);
	}
	_lastTime = [t timestamp];
}

- (void)macbox_endDrag
{
	BOOL wasDragging = _dragging;
	_tracking = _dragging = NO;
	if (!wasDragging) return;
	id d = _delegate;
	CGPoint mn = [self macbox_minOffset];
	BOOL overTop = [self contentOffset].y < mn.y - 0.5;
	BOOL willDecelerate = _paging || overTop;
	if ([d respondsToSelector:@selector(scrollViewDidEndDragging:willDecelerate:)]) [d scrollViewDidEndDragging:self willDecelerate:willDecelerate];
	__weak UIScrollView *me = self;
	void (^settled)(void) = ^{
		UIScrollView *s = me;
		if (!s) return;
		s->_decelerating = NO;
		id dd = s->_delegate;
		if ([dd respondsToSelector:@selector(scrollViewDidEndDecelerating:)]) [dd scrollViewDidEndDecelerating:s];
	};
	if (overTop) {
		BOOL trigger = _refresh != nil && [self macbox_pullDistance] >= kRefreshHeight;
		if (trigger) [_refresh macbox_userTriggered];
		_decelerating = YES;
		CGPoint top = [self macbox_minOffset];
		[self macbox_animateOffsetTo:top duration:0.3 done:settled];
		return;
	}
	if (_paging) {
		// A swipe: snap to the page the drag travelled towards (velocity decides past 300 pt/s).
		CGSize page = [self bounds].size;
		CGPoint o = [self contentOffset], m = [self macbox_maxOffset];
		CGFloat px = page.width > 0 ? o.x / page.width : 0, py = page.height > 0 ? o.y / page.height : 0;
		CGFloat tx = fabs(_velocity.x) > 300 ? (_velocity.x > 0 ? ceil(px) : floor(px)) : round(px);
		CGFloat ty = fabs(_velocity.y) > 300 ? (_velocity.y > 0 ? ceil(py) : floor(py)) : round(py);
		CGPoint snap = CGPointMake(fmin(fmax(tx * page.width, mn.x), m.x), fmin(fmax(ty * page.height, mn.y), m.y));
		id dd = _delegate;
		if ([dd respondsToSelector:@selector(scrollViewWillEndDragging:withVelocity:targetContentOffset:)]) {
			CGPoint target = snap;
			[dd scrollViewWillEndDragging:self withVelocity:CGPointMake(_velocity.x / 1000, _velocity.y / 1000) targetContentOffset:&target];
			snap = target;
		}
		if ([dd respondsToSelector:@selector(scrollViewWillBeginDecelerating:)]) [dd scrollViewWillBeginDecelerating:self];
		_decelerating = YES;
		if (MBAnimationsAllowed()) [self macbox_animateOffsetTo:snap duration:0.25 done:settled];
		else { [self macbox_setClampedOffset:[NSValue valueWithPoint:snap]]; settled(); }
	}
}

- (void)touchesEnded:(NSSet *)touches withEvent:(UIEvent *)event
{
	if (!_tracking) { [super touchesEnded:touches withEvent:event]; return; }
	BOOL tap = !_dragging;
	[self macbox_endDrag];
	if (tap) [super touchesEnded:touches withEvent:event];
}

- (void)touchesCancelled:(NSSet *)touches withEvent:(UIEvent *)event
{
	if (!_tracking) { [super touchesCancelled:touches withEvent:event]; return; }
	[self macbox_endDrag];
}

@end
