// MacboxUIKitGestures.m - compiled INTO UIKit.framework by runtime/uikit/build-uikit.sh.
//
// UIGestureRecognizer with tap, long-press, pan, screen-edge-pan, swipe (and inert pinch/rotation:
// one X pointer is one touch). Clean-room, from Apple's public UIKit documentation:
//   - The touch pipeline (MacboxUIKitTouch.m) asks MBGestureRecognizersForTouch() for the enabled
//     recognizers on the hit view and its ancestors, delivers every touch phase to them before the
//     view, and once one is Began/Recognized with cancelsTouchesInView the view gets
//     touchesCancelled instead of the rest of the sequence.
//   - Tap recognizers on an ancestor ignore touches on a UIControl (and pan/swipe ignore UISlider
//     and UISwitch), so buttons and text fields inside a view with a "dismiss keyboard" tap work.
//   - Only one recognizer of a touch sequence recognizes unless a delegate allows simultaneous
//     recognition; requireGestureRecognizerToFail: holds the dependent one until the other fails
//     (e.g. single tap waiting for a double tap, which fails 0.35 s after the last tap).
//   - Long press is timed by ticks from the tracking loop (a 50 ms tracking-mode timer).
// MACBOX_UIKIT_TRACE=gesture prints every state change.
#import "MacboxUIKitInternal.h"
#import <UIKit/UIGestureRecognizer.h>
#import <UIKit/UISwitch.h>

@interface MBTargetAction : NSObject {
@public
	__weak id target;
	SEL action;
}
@end
@implementation MBTargetAction
@end

static NSMutableArray *gPending; // recognizers that recognized while a required-to-fail one was possible
static NSArray *gCurrent;        // recognizers of the touch sequence in progress

@interface UIGestureRecognizer () {
@public
	NSMutableArray *_targets;
	UIGestureRecognizerState _state;
	__weak id<UIGestureRecognizerDelegate> _delegate;
	BOOL _disabled, _cancels, _delaysBegan, _delaysEnded, _exclusiveType;
	__weak UIView *_view;
	NSHashTable *_requireFail;
	UIGestureRecognizerState _pendingState;
	NSPoint _lastBase;          // last touch point, NSWindow base coordinates
	__weak NSWindow *_hostWin;
	NSUInteger _touches;
	NSString *_name;
}
- (void)macbox_setView:(UIView *)v;
@end

static const char *MBStateName(UIGestureRecognizerState s)
{
	static const char *n[] = {"possible", "began", "changed", "ended", "cancelled", "failed"};
	return s >= 0 && s <= 5 ? n[s] : "?";
}

@implementation UIGestureRecognizer

- (instancetype)init { return [self initWithTarget:nil action:NULL]; }
- (instancetype)initWithTarget:(id)target action:(SEL)action
{
	self = [super init];
	if (self) {
		_targets = [NSMutableArray array];
		_cancels = YES; _delaysEnded = YES; _exclusiveType = YES;
		_requireFail = [NSHashTable weakObjectsHashTable];
		if (target && action) [self addTarget:target action:action];
	}
	return self;
}
- (void)addTarget:(id)target action:(SEL)action
{
	MBTargetAction *ta = [MBTargetAction new];
	ta->target = target; ta->action = action;
	[_targets addObject:ta];
}
- (void)removeTarget:(id)target action:(SEL)action
{
	for (MBTargetAction *ta in [_targets copy])
		if ((target == nil || ta->target == target) && (action == NULL || ta->action == action)) [_targets removeObject:ta];
}
- (UIGestureRecognizerState)state { return _state; }
- (id<UIGestureRecognizerDelegate>)delegate { return _delegate; }
- (void)setDelegate:(id<UIGestureRecognizerDelegate>)d { _delegate = d; }
- (BOOL)isEnabled { return !_disabled; }
- (void)setEnabled:(BOOL)e
{
	_disabled = !e;
	if (!e && (_state == UIGestureRecognizerStateBegan || _state == UIGestureRecognizerStateChanged)) [self setState:UIGestureRecognizerStateCancelled];
}
- (UIView *)view { return _view; }
- (void)macbox_setView:(UIView *)v { _view = v; }
- (BOOL)cancelsTouchesInView { return _cancels; }
- (void)setCancelsTouchesInView:(BOOL)v { _cancels = v; }
- (BOOL)delaysTouchesBegan { return _delaysBegan; }
- (void)setDelaysTouchesBegan:(BOOL)v { _delaysBegan = v; }
- (BOOL)delaysTouchesEnded { return _delaysEnded; }
- (void)setDelaysTouchesEnded:(BOOL)v { _delaysEnded = v; }
- (BOOL)requiresExclusiveTouchType { return _exclusiveType; }
- (void)setRequiresExclusiveTouchType:(BOOL)v { _exclusiveType = v; }
- (NSString *)name { return _name; }
- (void)setName:(NSString *)n { _name = [n copy]; }
- (NSUInteger)numberOfTouches { return _touches; }
- (void)requireGestureRecognizerToFail:(UIGestureRecognizer *)other { if (other) [_requireFail addObject:other]; }
- (BOOL)canPreventGestureRecognizer:(UIGestureRecognizer *)g { return YES; }
- (BOOL)canBePreventedByGestureRecognizer:(UIGestureRecognizer *)g { return YES; }
- (void)ignoreTouch:(UITouch *)t forEvent:(UIEvent *)e {}

- (CGPoint)locationInView:(UIView *)view
{
	if (view == nil) {
		UIView *root = (UIView *)[_hostWin contentView];
		return root ? [root convertPoint:_lastBase fromView:nil] : _lastBase;
	}
	return [view convertPoint:_lastBase fromView:nil];
}
- (CGPoint)locationOfTouch:(NSUInteger)i inView:(UIView *)view { return [self locationInView:view]; }

- (void)macbox_track:(NSSet *)touches
{
	UITouch *t = [touches anyObject];
	if (t == nil) return;
	UIView *w = (UIView *)[t window];
	_hostWin = [w window];
	CGPoint p = [t locationInView:nil];        // UIWindow coordinates
	_lastBase = w ? [w convertPoint:p toView:nil] : p;
}

- (void)touchesBegan:(NSSet *)touches withEvent:(UIEvent *)event {}
- (void)touchesMoved:(NSSet *)touches withEvent:(UIEvent *)event {}
- (void)touchesEnded:(NSSet *)touches withEvent:(UIEvent *)event {}
- (void)touchesCancelled:(NSSet *)touches withEvent:(UIEvent *)event { [self setState:UIGestureRecognizerStateFailed]; }
- (void)reset {}

- (void)macbox_fire
{
	if (MacboxUIKitTrace("gesture")) fprintf(stderr, "[uikit-gesture] %s %s\n", object_getClassName(self), MBStateName(_state));
	for (MBTargetAction *ta in [_targets copy]) {
		id t = ta->target;
		if (t && ta->action) ((void (*)(id, SEL, id))objc_msgSend)(t, ta->action, self);
	}
	MacboxUIKitScheduleUpdate();
}

static BOOL MBSimultaneous(UIGestureRecognizer *a, UIGestureRecognizer *b)
{
	id da = a->_delegate, db = b->_delegate;
	if ([da respondsToSelector:@selector(gestureRecognizer:shouldRecognizeSimultaneouslyWithGestureRecognizer:)] &&
	    [da gestureRecognizer:a shouldRecognizeSimultaneouslyWithGestureRecognizer:b]) return YES;
	if ([db respondsToSelector:@selector(gestureRecognizer:shouldRecognizeSimultaneouslyWithGestureRecognizer:)] &&
	    [db gestureRecognizer:b shouldRecognizeSimultaneouslyWithGestureRecognizer:a]) return YES;
	return NO;
}

- (BOOL)macbox_waitingOnFailure
{
	for (UIGestureRecognizer *o in _requireFail) if (o->_state == UIGestureRecognizerStatePossible && !o->_disabled) return YES;
	id d = _delegate;
	for (UIGestureRecognizer *o in gCurrent) {
		if (o == self || o->_state != UIGestureRecognizerStatePossible) continue;
		if ([d respondsToSelector:@selector(gestureRecognizer:shouldRequireFailureOfGestureRecognizer:)] && [d gestureRecognizer:self shouldRequireFailureOfGestureRecognizer:o]) return YES;
		id od = o->_delegate;
		if ([od respondsToSelector:@selector(gestureRecognizer:shouldBeRequiredToFailByGestureRecognizer:)] && [od gestureRecognizer:o shouldBeRequiredToFailByGestureRecognizer:self]) return YES;
	}
	return NO;
}

- (void)setState:(UIGestureRecognizerState)s
{
	UIGestureRecognizerState old = _state;
	if (s == old && s != UIGestureRecognizerStateChanged) return;
	BOOL starting = old == UIGestureRecognizerStatePossible && (s == UIGestureRecognizerStateBegan || s == UIGestureRecognizerStateRecognized);
	if (starting) {
		id d = _delegate;
		BOOL ok = YES;
		if ([d respondsToSelector:@selector(gestureRecognizerShouldBegin:)]) ok = [d gestureRecognizerShouldBegin:self];
		if (ok && _view) ok = [_view gestureRecognizerShouldBegin:self];
		if (!ok) s = UIGestureRecognizerStateFailed;
		else if ([self macbox_waitingOnFailure]) {
			_pendingState = s;
			if (!gPending) gPending = [NSMutableArray array];
			if (![gPending containsObject:self]) [gPending addObject:self];
			if (MacboxUIKitTrace("gesture")) fprintf(stderr, "[uikit-gesture] %s waits for another recognizer to fail\n", object_getClassName(self));
			return;
		}
	}
	_state = s;
	if (MacboxUIKitTrace("gesture") && s != UIGestureRecognizerStateChanged) fprintf(stderr, "[uikit-gesture] %s -> %s\n", object_getClassName(self), MBStateName(s));
	if (starting && s != UIGestureRecognizerStateFailed) {
		// others in this touch sequence stop, unless recognition is simultaneous
		for (UIGestureRecognizer *o in gCurrent)
			if (o != self && o->_state == UIGestureRecognizerStatePossible && !MBSimultaneous(self, o) && ![o->_requireFail containsObject:self])
				o->_state = UIGestureRecognizerStateFailed;
		for (UIGestureRecognizer *p in [gPending copy]) // those waiting on us fail
			if ([p->_requireFail containsObject:self]) { [gPending removeObject:p]; p->_state = UIGestureRecognizerStateFailed; }
	}
	if (s == UIGestureRecognizerStateBegan || s == UIGestureRecognizerStateChanged || s == UIGestureRecognizerStateEnded || s == UIGestureRecognizerStateCancelled)
		[self macbox_fire];
	if (s == UIGestureRecognizerStateFailed) {
		for (UIGestureRecognizer *p in [gPending copy]) {
			if (![p->_requireFail containsObject:self] || [p macbox_waitingOnFailure]) continue;
			[gPending removeObject:p];
			UIGestureRecognizerState ps = p->_pendingState;
			p->_state = UIGestureRecognizerStatePossible;
			[p setState:ps];
			if (p->_state == UIGestureRecognizerStateEnded) { p->_state = UIGestureRecognizerStatePossible; [p reset]; }
		}
	}
}

- (void)macbox_resetIfDone
{
	if (_state == UIGestureRecognizerStateEnded || _state == UIGestureRecognizerStateCancelled || _state == UIGestureRecognizerStateFailed) {
		_state = UIGestureRecognizerStatePossible;
		_touches = 0;
		[self reset];
	}
}
- (BOOL)macbox_wantsTicks { return NO; }
- (void)macbox_tick:(NSTimeInterval)now {}
- (BOOL)macbox_staysPossibleAcrossTouches { return NO; }
@end

// ---------------------------------------------------------------------------------------------
static CGFloat MBDist(NSPoint a, NSPoint b) { return hypot(a.x - b.x, a.y - b.y); }

@implementation UITapGestureRecognizer {
	NSUInteger _taps, _touchesRequired, _count;
	NSPoint _start;
	BOOL _down;
}
- (instancetype)initWithTarget:(id)t action:(SEL)a { self = [super initWithTarget:t action:a]; if (self) { _taps = 1; _touchesRequired = 1; } return self; }
- (NSUInteger)numberOfTapsRequired { return _taps; }
- (void)setNumberOfTapsRequired:(NSUInteger)n { _taps = n ? n : 1; }
- (NSUInteger)numberOfTouchesRequired { return _touchesRequired; }
- (void)setNumberOfTouchesRequired:(NSUInteger)n { _touchesRequired = n ? n : 1; }
- (BOOL)macbox_staysPossibleAcrossTouches { return _count > 0; }
- (void)timeout:(id)x { if (_state == UIGestureRecognizerStatePossible && _count > 0) { [self setState:UIGestureRecognizerStateFailed]; [self macbox_resetIfDone]; } }
- (void)touchesBegan:(NSSet *)touches withEvent:(UIEvent *)event
{
	[NSObject cancelPreviousPerformRequestsWithTarget:self selector:@selector(timeout:) object:nil];
	[self macbox_track:touches];
	_touches = 1;
	if (_touchesRequired > 1) { [self setState:UIGestureRecognizerStateFailed]; return; }
	_start = _lastBase;
	_down = YES;
}
- (void)touchesMoved:(NSSet *)touches withEvent:(UIEvent *)event
{
	[self macbox_track:touches];
	if (MBDist(_lastBase, _start) > 10) [self setState:UIGestureRecognizerStateFailed];
}
- (void)touchesEnded:(NSSet *)touches withEvent:(UIEvent *)event
{
	[self macbox_track:touches];
	_down = NO;
	_count++;
	if (_count >= _taps) [self setState:UIGestureRecognizerStateRecognized];
	else [self performSelector:@selector(timeout:) withObject:nil afterDelay:0.35 inModes:@[NSDefaultRunLoopMode, NSEventTrackingRunLoopMode]];
}
- (void)reset { _count = 0; _down = NO; [NSObject cancelPreviousPerformRequestsWithTarget:self selector:@selector(timeout:) object:nil]; }
@end

@implementation UILongPressGestureRecognizer {
	NSUInteger _taps, _touchesRequired;
	NSTimeInterval _min, _t0;
	CGFloat _allow;
	NSPoint _start;
	BOOL _down;
}
- (instancetype)initWithTarget:(id)t action:(SEL)a { self = [super initWithTarget:t action:a]; if (self) { _min = 0.5; _allow = 10; _touchesRequired = 1; } return self; }
- (NSUInteger)numberOfTapsRequired { return _taps; }
- (void)setNumberOfTapsRequired:(NSUInteger)n { _taps = n; }
- (NSUInteger)numberOfTouchesRequired { return _touchesRequired; }
- (void)setNumberOfTouchesRequired:(NSUInteger)n { _touchesRequired = n ? n : 1; }
- (NSTimeInterval)minimumPressDuration { return _min; }
- (void)setMinimumPressDuration:(NSTimeInterval)d { _min = d; }
- (CGFloat)allowableMovement { return _allow; }
- (void)setAllowableMovement:(CGFloat)a { _allow = a; }
- (BOOL)macbox_wantsTicks { return _down && _state == UIGestureRecognizerStatePossible; }
- (void)macbox_tick:(NSTimeInterval)now
{
	if (_down && _state == UIGestureRecognizerStatePossible && now - _t0 >= _min) [self setState:UIGestureRecognizerStateBegan];
}
- (void)touchesBegan:(NSSet *)touches withEvent:(UIEvent *)event
{
	[self macbox_track:touches];
	_touches = 1;
	_start = _lastBase;
	_t0 = [NSDate timeIntervalSinceReferenceDate];
	_down = YES;
}
- (void)touchesMoved:(NSSet *)touches withEvent:(UIEvent *)event
{
	[self macbox_track:touches];
	[self macbox_tick:[NSDate timeIntervalSinceReferenceDate]];
	if (_state == UIGestureRecognizerStatePossible) { if (MBDist(_lastBase, _start) > _allow) [self setState:UIGestureRecognizerStateFailed]; }
	else if (_state == UIGestureRecognizerStateBegan || _state == UIGestureRecognizerStateChanged) [self setState:UIGestureRecognizerStateChanged];
}
- (void)touchesEnded:(NSSet *)touches withEvent:(UIEvent *)event
{
	[self macbox_track:touches];
	[self macbox_tick:[NSDate timeIntervalSinceReferenceDate]];
	_down = NO;
	if (_state == UIGestureRecognizerStateBegan || _state == UIGestureRecognizerStateChanged) [self setState:UIGestureRecognizerStateEnded];
	else [self setState:UIGestureRecognizerStateFailed];
}
- (void)touchesCancelled:(NSSet *)touches withEvent:(UIEvent *)event
{
	_down = NO;
	[self setState:(_state == UIGestureRecognizerStateBegan || _state == UIGestureRecognizerStateChanged) ? UIGestureRecognizerStateCancelled : UIGestureRecognizerStateFailed];
}
- (void)reset { _down = NO; }
@end

@implementation UIPanGestureRecognizer {
	NSUInteger _minT, _maxT;
	NSPoint _start, _prev;
	NSTimeInterval _prevT, _lastT;
	CGPoint _velocity; // base coordinates per second
}
- (instancetype)initWithTarget:(id)t action:(SEL)a { self = [super initWithTarget:t action:a]; if (self) { _minT = 1; _maxT = NSUIntegerMax; } return self; }
- (NSUInteger)minimumNumberOfTouches { return _minT; }
- (void)setMinimumNumberOfTouches:(NSUInteger)n { _minT = n; }
- (NSUInteger)maximumNumberOfTouches { return _maxT; }
- (void)setMaximumNumberOfTouches:(NSUInteger)n { _maxT = n; }
- (BOOL)macbox_edgeOK:(NSPoint)p { return YES; }
- (void)touchesBegan:(NSSet *)touches withEvent:(UIEvent *)event
{
	[self macbox_track:touches];
	_touches = 1;
	if (_minT > 1) { [self setState:UIGestureRecognizerStateFailed]; return; }
	_start = _prev = _lastBase;
	_prevT = _lastT = [[touches anyObject] timestamp];
	_velocity = CGPointZero;
	if (![self macbox_edgeOK:_start]) [self setState:UIGestureRecognizerStateFailed];
}
- (void)touchesMoved:(NSSet *)touches withEvent:(UIEvent *)event
{
	[self macbox_track:touches];
	NSTimeInterval t = [[touches anyObject] timestamp];
	if (t - _lastT > 0.0005) {
		_velocity = CGPointMake((_lastBase.x - _prev.x) / (t - _lastT), (_lastBase.y - _prev.y) / (t - _lastT));
		_prev = _lastBase; _lastT = t;
	}
	if (_state == UIGestureRecognizerStatePossible) { if (MBDist(_lastBase, _start) >= 10) [self setState:UIGestureRecognizerStateBegan]; }
	else if (_state == UIGestureRecognizerStateBegan || _state == UIGestureRecognizerStateChanged) [self setState:UIGestureRecognizerStateChanged];
}
- (void)touchesEnded:(NSSet *)touches withEvent:(UIEvent *)event
{
	[self macbox_track:touches];
	if (_state == UIGestureRecognizerStateBegan || _state == UIGestureRecognizerStateChanged) [self setState:UIGestureRecognizerStateEnded];
	else [self setState:UIGestureRecognizerStateFailed];
}
- (void)touchesCancelled:(NSSet *)touches withEvent:(UIEvent *)event
{
	[self setState:(_state == UIGestureRecognizerStateBegan || _state == UIGestureRecognizerStateChanged) ? UIGestureRecognizerStateCancelled : UIGestureRecognizerStateFailed];
}
// Window base coordinates have y up; UIKit translations have y down (views are flipped).
- (CGPoint)translationInView:(UIView *)view { return CGPointMake(_lastBase.x - _start.x, -(_lastBase.y - _start.y)); }
- (void)setTranslation:(CGPoint)tr inView:(UIView *)view { _start = NSMakePoint(_lastBase.x - tr.x, _lastBase.y + tr.y); }
- (CGPoint)velocityInView:(UIView *)view { return CGPointMake(_velocity.x, -_velocity.y); }
@end

@implementation UIScreenEdgePanGestureRecognizer {
	UIRectEdge _edges;
}
- (UIRectEdge)edges { return _edges; }
- (void)setEdges:(UIRectEdge)e { _edges = e; }
- (BOOL)macbox_edgeOK:(NSPoint)base
{
	UIView *v = [self view];
	if (v == nil) return NO;
	CGPoint p = [v convertPoint:base fromView:nil];
	NSRect b = [v bounds];
	return ((_edges & UIRectEdgeLeft) && p.x < 20) || ((_edges & UIRectEdgeRight) && p.x > NSMaxX(b) - 20) ||
	       ((_edges & UIRectEdgeTop) && p.y < 20) || ((_edges & UIRectEdgeBottom) && p.y > NSMaxY(b) - 20);
}
@end

@implementation UISwipeGestureRecognizer {
	NSUInteger _touchesRequired;
	UISwipeGestureRecognizerDirection _dir;
	NSPoint _start;
	NSTimeInterval _t0;
}
- (instancetype)initWithTarget:(id)t action:(SEL)a { self = [super initWithTarget:t action:a]; if (self) { _touchesRequired = 1; _dir = UISwipeGestureRecognizerDirectionRight; } return self; }
- (NSUInteger)numberOfTouchesRequired { return _touchesRequired; }
- (void)setNumberOfTouchesRequired:(NSUInteger)n { _touchesRequired = n ? n : 1; }
- (UISwipeGestureRecognizerDirection)direction { return _dir; }
- (void)setDirection:(UISwipeGestureRecognizerDirection)d { _dir = d; }
- (void)touchesBegan:(NSSet *)touches withEvent:(UIEvent *)event
{
	[self macbox_track:touches];
	_touches = 1;
	_start = _lastBase;
	_t0 = [[touches anyObject] timestamp];
}
// A swipe: at least 50 pt in an allowed direction within 0.8 s, mostly straight.
- (void)macbox_check:(NSTimeInterval)t final:(BOOL)final
{
	if (_state != UIGestureRecognizerStatePossible) return;
	CGFloat dx = _lastBase.x - _start.x, dy = -(_lastBase.y - _start.y); // UIKit: y down
	UISwipeGestureRecognizerDirection d = 0;
	CGFloat along = 0, across = 0;
	if (fabs(dx) >= fabs(dy)) { d = dx > 0 ? UISwipeGestureRecognizerDirectionRight : UISwipeGestureRecognizerDirectionLeft; along = fabs(dx); across = fabs(dy); }
	else { d = dy > 0 ? UISwipeGestureRecognizerDirectionDown : UISwipeGestureRecognizerDirectionUp; along = fabs(dy); across = fabs(dx); }
	if (t - _t0 > 0.8) { [self setState:UIGestureRecognizerStateFailed]; return; }
	if (along >= 50 && across <= along / 2) {
		if (_dir & d) [self setState:UIGestureRecognizerStateRecognized];
		else [self setState:UIGestureRecognizerStateFailed];
		return;
	}
	if (across > 40 && !(_dir & (fabs(dx) >= fabs(dy) ? (UISwipeGestureRecognizerDirectionUp | UISwipeGestureRecognizerDirectionDown) : (UISwipeGestureRecognizerDirectionLeft | UISwipeGestureRecognizerDirectionRight))))
		[self setState:UIGestureRecognizerStateFailed];
	else if (final) [self setState:UIGestureRecognizerStateFailed];
}
- (void)touchesMoved:(NSSet *)touches withEvent:(UIEvent *)event { [self macbox_track:touches]; [self macbox_check:[[touches anyObject] timestamp] final:NO]; }
- (void)touchesEnded:(NSSet *)touches withEvent:(UIEvent *)event { [self macbox_track:touches]; [self macbox_check:[[touches anyObject] timestamp] final:YES]; }
@end

@implementation UIPinchGestureRecognizer {
	CGFloat _scale;
}
- (CGFloat)scale { return _scale ?: 1; }
- (void)setScale:(CGFloat)s { _scale = s; }
- (CGFloat)velocity { return 0; }
- (void)touchesBegan:(NSSet *)touches withEvent:(UIEvent *)event { [self setState:UIGestureRecognizerStateFailed]; }
@end

@implementation UIRotationGestureRecognizer {
	CGFloat _rotation;
}
- (CGFloat)rotation { return _rotation; }
- (void)setRotation:(CGFloat)r { _rotation = r; }
- (CGFloat)velocity { return 0; }
- (void)touchesBegan:(NSSet *)touches withEvent:(UIEvent *)event { [self setState:UIGestureRecognizerStateFailed]; }
@end

// ---------------------------------------------------------------------------------------------
@implementation UIView (MacboxGestures)
- (NSArray *)gestureRecognizers { MBViewState *s = MBStateIfAny(self); return s && [s->gestureRecognizers count] ? [s->gestureRecognizers copy] : nil; }
- (void)setGestureRecognizers:(NSArray *)grs
{
	for (UIGestureRecognizer *g in [self gestureRecognizers]) [self removeGestureRecognizer:g];
	for (UIGestureRecognizer *g in grs) [self addGestureRecognizer:g];
}
- (void)addGestureRecognizer:(UIGestureRecognizer *)g
{
	if (g == nil) return;
	UIView *old = [g view];
	if (old == self) return;
	if (old) [old removeGestureRecognizer:g];
	MBViewState *s = MBState(self);
	if (!s->gestureRecognizers) s->gestureRecognizers = [NSMutableArray array];
	[s->gestureRecognizers addObject:g];
	[g macbox_setView:self];
}
- (void)removeGestureRecognizer:(UIGestureRecognizer *)g
{
	MBViewState *s = MBStateIfAny(self);
	if (s == nil || ![s->gestureRecognizers containsObject:g]) return;
	[s->gestureRecognizers removeObjectIdenticalTo:g];
	[g macbox_setView:nil];
}
- (BOOL)gestureRecognizerShouldBegin:(UIGestureRecognizer *)g { return YES; }
@end

// ---------------------------------------------------------------------------------------------
// Pipeline entry points (MacboxUIKitTouch.m)
NSArray *MBGestureRecognizersForTouch(UIView *hit, UITouch *touch, UIEvent *event)
{
	NSMutableArray *out = [NSMutableArray array];
	BOOL onControl = [hit isKindOfClass:[UIControl class]];
	BOOL onSliderOrSwitch = [hit isKindOfClass:[UISlider class]] || [hit isKindOfClass:[UISwitch class]];
	for (NSView *v = hit; v != nil; v = [v superview]) {
		if (![v isKindOfClass:[UIView class]]) break;
		MBViewState *vs = MBStateIfAny((UIView *)v);
		if (vs == nil) continue;
		for (UIGestureRecognizer *g in [vs->gestureRecognizers copy]) {
			if (![g isEnabled]) continue;
			if (v != hit && onControl && ([g isKindOfClass:[UITapGestureRecognizer class]] || [g isKindOfClass:[UILongPressGestureRecognizer class]])) continue;
			if (v != hit && onSliderOrSwitch && ([g isKindOfClass:[UIPanGestureRecognizer class]] || [g isKindOfClass:[UISwipeGestureRecognizer class]])) continue;
			if (![g macbox_staysPossibleAcrossTouches]) [g macbox_resetIfDone];
			id d = [g delegate];
			if ([d respondsToSelector:@selector(gestureRecognizer:shouldReceiveTouch:)] && ![d gestureRecognizer:g shouldReceiveTouch:touch]) continue;
			if (g->_state == UIGestureRecognizerStateFailed) continue;
			[out addObject:g];
		}
	}
	gCurrent = out;
	return out;
}

void MBGestureDeliver(NSArray *grs, int phase, NSSet *touches, UIEvent *event)
{
	gCurrent = grs;
	for (UIGestureRecognizer *g in grs) {
		UIGestureRecognizerState s = g->_state;
		if (s != UIGestureRecognizerStatePossible && s != UIGestureRecognizerStateBegan && s != UIGestureRecognizerStateChanged) continue;
		if ([gPending containsObject:g]) continue;
		switch (phase) {
		case UITouchPhaseBegan: [g touchesBegan:touches withEvent:event]; break;
		case UITouchPhaseMoved: [g touchesMoved:touches withEvent:event]; break;
		case UITouchPhaseEnded: [g touchesEnded:touches withEvent:event]; break;
		default: [g touchesCancelled:touches withEvent:event]; break;
		}
	}
}

BOOL MBGestureWantsTicks(NSArray *grs)
{
	for (UIGestureRecognizer *g in grs) if ([g macbox_wantsTicks]) return YES;
	return NO;
}
void MBGestureTick(NSArray *grs, NSTimeInterval now)
{
	gCurrent = grs;
	for (UIGestureRecognizer *g in grs) [g macbox_tick:now];
}
BOOL MBGestureCancelsView(NSArray *grs)
{
	for (UIGestureRecognizer *g in grs) {
		UIGestureRecognizerState s = g->_state;
		if ([g cancelsTouchesInView] && (s == UIGestureRecognizerStateBegan || s == UIGestureRecognizerStateChanged || s == UIGestureRecognizerStateEnded))
			return YES;
	}
	return NO;
}
void MBGestureTouchSequenceEnded(NSArray *grs)
{
	for (UIGestureRecognizer *g in grs) {
		if ([gPending containsObject:g]) continue;
		if (g->_state == UIGestureRecognizerStateBegan || g->_state == UIGestureRecognizerStateChanged) [g setState:UIGestureRecognizerStateCancelled];
		if (![g macbox_staysPossibleAcrossTouches] || g->_state != UIGestureRecognizerStatePossible) [g macbox_resetIfDone];
	}
	gCurrent = nil;
}
