// MacboxUIKitAnimation.m - compiled INTO UIKit.framework by runtime/uikit/build-uikit.sh.
//
// UIView animations, CADisplayLink, and the drawing of alpha and transform. Clean-room, from
// Apple's public UIKit and Core Animation documentation.
//
// Model and presentation. Inside an animation block a property change sets the model value at once
// (getters return the new value, as on iOS) and adds a track: the difference between the old and
// the new model value, which decays to zero over the duration along the timing curve. What is on
// screen (the NSView's own frame, alpha, background colour and transform) is the model plus the
// remaining difference of every track: tracks add up as Core Animation's additive animations do,
// so a new animation of the same property starts from what is on screen, and each completion
// still runs when its own animation ends (finished = YES). Animatable: frame (also through center
// and bounds size), alpha, backgroundColor, transform.
//
// Timing. A CADisplayLink (an NSTimer at 60 Hz in the default, event-tracking and modal run-loop
// modes) advances every track from the elapsed wall-clock time, so a slow frame does not stretch
// the animation. It runs only while something animates. Curves: ease-in-out, ease-in, ease-out,
// linear (cubic Beziers as in CAMediaTimingFunction), and a damped spring for
// usingSpringWithDamping:. Completions run in the order the animations end, after that frame's
// values are on screen.
//
// Drawing. June Onyx2D ignores the context alpha for fills and text, so a view's effective alpha
// (its own times its ancestors') multiplies the colours the extension draws with (MBSetFill,
// MBSetStroke, MBDrawText) and the context alpha for images. Transforms are drawn by concatenating
// each transformed ancestor's transform (about its centre) to the CTM in -setUpGState; drawing is
// still clipped to the untransformed frame, so a scale above 1 is cut at the frame's edge.
//
// MACBOX_UIKIT_TRACE=anim prints each animation's begin and end with the frames it was drawn in.
// MACBOX_UIKIT_ANIMATIONS=0 applies every change at once (completions on the next run-loop turn).
#import "MacboxUIKitInternal.h"
#import <QuartzCore/QuartzCore.h>
#import "UIKitPrivate.h"
#include <dlfcn.h>

static BOOL MBAT(void) { return MacboxUIKitTrace("anim"); }

// =============================================================================================
// CADisplayLink (Darling's June QuartzCore has none)
@implementation CADisplayLink {
	__weak id _target;
	SEL _sel;
	NSTimer *_timer;
	BOOL _paused;
	CFTimeInterval _timestamp, _target_ts;
	NSInteger _fps;
	NSMutableArray *_modes;
	NSRunLoop *_runLoop;
}
+ (CADisplayLink *)displayLinkWithTarget:(id)target selector:(SEL)sel
{
	CADisplayLink *l = [self new];
	l->_target = target; l->_sel = sel; l->_modes = [NSMutableArray array];
	return l;
}
- (CFTimeInterval)duration { return 1.0 / (_fps > 0 ? _fps : 60); }
- (CFTimeInterval)timestamp { return _timestamp; }
- (CFTimeInterval)targetTimestamp { return _target_ts; }
- (NSInteger)preferredFramesPerSecond { return _fps; }
- (void)setPreferredFramesPerSecond:(NSInteger)f { _fps = f; [self macbox_restart]; }
- (NSInteger)frameInterval { return _fps > 0 ? MAX(1, 60 / _fps) : 1; }
- (void)setFrameInterval:(NSInteger)i { [self setPreferredFramesPerSecond:i > 0 ? 60 / i : 0]; }
- (BOOL)isPaused { return _paused; }
// Pausing parks the timer (fire date in the distant future) instead of invalidating it, so a
// link that pauses and resumes often does not create and destroy run-loop timers.
- (void)setPaused:(BOOL)p
{
	if (p == _paused) return;
	_paused = p;
	[_timer setFireDate:p ? [NSDate distantFuture] : [NSDate dateWithTimeIntervalSinceNow:[self duration]]];
}
- (void)macbox_fire:(NSTimer *)t
{
	if (_paused) return;
	id target = _target;
	if (target == nil) { [self invalidate]; return; }
	_timestamp = CACurrentMediaTime();
	_target_ts = _timestamp + [self duration];
	((void (*)(id, SEL, id))objc_msgSend)(target, _sel, self);
}
- (void)macbox_restart
{
	if (_timer == nil) return;
	[_timer invalidate];
	_timer = [NSTimer timerWithTimeInterval:[self duration] target:self selector:@selector(macbox_fire:) userInfo:nil repeats:YES];
	for (NSString *m in _modes) [_runLoop addTimer:_timer forMode:m];
}
- (void)addToRunLoop:(NSRunLoop *)rl forMode:(NSRunLoopMode)mode
{
	_runLoop = rl;
	NSArray *modes = [mode isEqual:NSRunLoopCommonModes] ? @[NSDefaultRunLoopMode, NSEventTrackingRunLoopMode, NSModalPanelRunLoopMode] : @[mode];
	if (_timer == nil) _timer = [NSTimer timerWithTimeInterval:[self duration] target:self selector:@selector(macbox_fire:) userInfo:nil repeats:YES];
	for (NSString *m in modes) if (![_modes containsObject:m]) { [_modes addObject:m]; [rl addTimer:_timer forMode:m]; }
}
- (void)removeFromRunLoop:(NSRunLoop *)rl forMode:(NSRunLoopMode)mode { [_modes removeObject:mode]; if ([_modes count] == 0) [self invalidate]; }
- (void)invalidate { [_timer invalidate]; _timer = nil; [_modes removeAllObjects]; }
@end

// =============================================================================================
// Timing curves
enum { MBCurveEaseInOut, MBCurveEaseIn, MBCurveEaseOut, MBCurveLinear, MBCurveSpring };

static double MBBezier(double t, double x1, double y1, double x2, double y2)
{
	// solve x(s) = t for s (Newton, then bisection), return y(s)
	double s = t;
	for (int i = 0; i < 8; i++) {
		double x = 3 * (1 - s) * (1 - s) * s * x1 + 3 * (1 - s) * s * s * x2 + s * s * s - t;
		double dx = 3 * (1 - s) * (1 - s) * x1 + 6 * (1 - s) * s * (x2 - x1) + 3 * s * s * (1 - x2);
		if (fabs(x) < 1e-6) break;
		if (fabs(dx) < 1e-6) break;
		s -= x / dx;
	}
	if (s < 0 || s > 1) { double lo = 0, hi = 1; s = t; for (int i = 0; i < 30; i++) { double x = 3 * (1 - s) * (1 - s) * s * x1 + 3 * (1 - s) * s * s * x2 + s * s * s; if (x < t) lo = s; else hi = s; s = (lo + hi) / 2; } }
	return 3 * (1 - s) * (1 - s) * s * y1 + 3 * (1 - s) * s * s * y2 + s * s * s;
}

typedef struct { int curve; double damping, velocity; } MBTiming;

// Progress 0..1 (a spring may overshoot) at normalised time t in 0..1.
static double MBProgress(MBTiming tm, double t)
{
	if (t <= 0) return 0;
	if (t >= 1) return 1;
	switch (tm.curve) {
	case MBCurveLinear: return t;
	case MBCurveEaseIn: return MBBezier(t, 0.42, 0, 1, 1);
	case MBCurveEaseOut: return MBBezier(t, 0, 0, 0.58, 1);
	case MBCurveSpring: {
		// a damped oscillator from 0 to 1 that settles (to 0.1 %) at t = 1
		double z = fmin(fmax(tm.damping, 0.05), 1.0);
		double w = log(1000) / z, v = -tm.velocity;  // initial velocity in "distance per duration"
		if (z >= 0.999) return 1 - exp(-w * t) * (1 + (w + v) * t);
		double wd = w * sqrt(1 - z * z);
		return 1 - exp(-z * w * t) * (cos(wd * t) + ((z * w + v) / wd) * sin(wd * t));
	}
	default: return MBBezier(t, 0.42, 0, 0.58, 1);
	}
}

// =============================================================================================
// Groups, tracks, per-view records
enum { MBPFrame, MBPAlpha, MBPColor, MBPTransform, MBPCount };

@interface MBAnimGroup : NSObject {
@public
	void (^completion)(BOOL);
	NSInteger seq, pending, frames;
	double begin, end;
	BOOL cancelled, done;
}
@end
@implementation MBAnimGroup
@end

@interface MBTrack : NSObject {
@public
	int prop;
	double d[6];
	double start, duration;
	MBTiming tm;
	BOOL repeat, autoreverse;
	MBAnimGroup *group;
	// custom tracks (prop < 0): step(progress) every frame
	void (^step)(double);
	__weak UIView *owner;
	NSString *key;
}
@end
@implementation MBTrack
@end

@interface MBAnimRecord : NSObject {
@public
	BOOL has[MBPCount];
	double model[MBPCount][6];
	NSMutableArray *tracks;
}
@end
@implementation MBAnimRecord
- (instancetype)init { self = [super init]; if (self) tracks = [NSMutableArray array]; return self; }
@end

typedef struct {
	NSTimeInterval duration, delay;
	MBTiming tm;
	BOOL repeat, autoreverse;
	MBAnimGroup *__unsafe_unretained group;
} MBAnimContext;

static MBAnimContext gCtx[16];
static int gCtxDepth;
static int gWithoutAnimation;
static BOOL gAnimationsEnabled = YES;
static NSMapTable *gRecords;             // UIView (weak) -> MBAnimRecord
static NSMutableArray *gCustom;          // custom MBTracks
static NSMutableArray *gGroups;          // groups with pending tracks
static CADisplayLink *gLink;
static NSInteger gSeq;
static int gFrameTrackViews;             // views whose frame getter returns the model
__unsafe_unretained UIView *MBAnimPassThrough;   // setters on this view go straight to NSView

static double MBNow(void) { return CACurrentMediaTime(); }

BOOL MBAnimationsAllowed(void)
{
	static int env = -1;
	if (env < 0) { const char *e = getenv("MACBOX_UIKIT_ANIMATIONS"); env = !(e && strcmp(e, "0") == 0); }
	return env && gAnimationsEnabled && gWithoutAnimation == 0;
}
static BOOL MBCapturing(void) { return gCtxDepth > 0 && MBAnimationsAllowed(); }

static MBAnimRecord *MBRecord(UIView *v, BOOL create)
{
	if (gRecords == nil) gRecords = [NSMapTable weakToStrongObjectsMapTable];
	MBAnimRecord *r = [gRecords objectForKey:v];
	if (r == nil && create) { r = [MBAnimRecord new]; [gRecords setObject:r forKey:v]; }
	return r;
}
static BOOL MBHasTracks(MBAnimRecord *r, int prop)
{
	for (MBTrack *t in r->tracks) if (t->prop == prop) return YES;
	return NO;
}
BOOL MBAnimInvolved(UIView *v, int prop)
{
	if (MBCapturing()) return YES;
	MBAnimRecord *r = gRecords ? [gRecords objectForKey:v] : nil;
	return r != nil && r->has[prop];
}

static void MBStartLink(void);

static void MBAddTrack(UIView *v, MBAnimRecord *r, int prop, const double *oldv, const double *newv, int n)
{
	MBAnimContext *c = &gCtx[gCtxDepth - 1];
	MBTrack *t = [MBTrack new];
	t->prop = prop;
	for (int i = 0; i < n; i++) t->d[i] = oldv[i] - newv[i];
	t->start = MBNow() + c->delay;
	t->duration = c->duration;
	t->tm = c->tm;
	t->repeat = c->repeat; t->autoreverse = c->autoreverse;
	t->group = c->group;
	t->group->pending++;
	[r->tracks addObject:t];
	MBStartLink();
}

// Progress of a track at time `now` (0 before its delay has passed).
static double MBTrackProgress(MBTrack *t, double now, BOOL *ended)
{
	double el = now - t->start;
	*ended = NO;
	if (el < 0) return 0;
	double u = t->duration > 0 ? el / t->duration : 1;
	if (t->repeat) {
		double cycle = t->autoreverse ? 2 : 1;
		u = fmod(u, cycle);
		if (u > 1) u = 2 - u;
		return MBProgress(t->tm, u);
	}
	if (t->autoreverse) {
		if (u >= 2) { *ended = YES; return 1; }
		return u <= 1 ? MBProgress(t->tm, u) : 1 - MBProgress(t->tm, u - 1) + 0; // back to the start, then jump to the model
	}
	if (u >= 1) { *ended = YES; return 1; }
	return MBProgress(t->tm, u);
}

// --- reading and writing the on-screen (NSView) values -----------------------------------------
static IMP gNSViewFrame;
static NSRect MBActualFrame(UIView *v) { return ((NSRect (*)(id, SEL))gNSViewFrame)(v, @selector(frame)); }

static void MBValues(UIView *v, int prop, double *o)
{
	switch (prop) {
	case MBPFrame: { NSRect f = MBActualFrame(v); o[0] = f.origin.x; o[1] = f.origin.y; o[2] = f.size.width; o[3] = f.size.height; break; }
	case MBPAlpha: o[0] = [v alphaValue]; break;
	case MBPColor: {
		UIColor *c = v->_uiBackgroundColor;
		CGFloat r = 0, g = 0, b = 0, a = 0;
		if (c) [c getRed:&r green:&g blue:&b alpha:&a];
		o[0] = r; o[1] = g; o[2] = b; o[3] = a;
		break;
	}
	case MBPTransform: { CGAffineTransform t = v->_uiTransform; o[0] = t.a; o[1] = t.b; o[2] = t.c; o[3] = t.d; o[4] = t.tx; o[5] = t.ty; break; }
	}
}
static int MBWidth(int prop) { return prop == MBPFrame || prop == MBPColor ? 4 : (prop == MBPAlpha ? 1 : 6); }

static void MBInvalidateIn(UIView *v, NSRect r)
{
	NSView *sup = [v superview];
	if (sup) [sup setNeedsDisplayInRect:NSInsetRect(r, -1, -1)];
	else [v setNeedsDisplay:YES];
}

static void MBApplyPresentation(UIView *v, int prop, const double *p)
{
	NSRect before = MBActualFrame(v);
	__unsafe_unretained UIView *prev = MBAnimPassThrough;
	MBAnimPassThrough = v;
	switch (prop) {
	case MBPFrame: {
		NSRect f = NSMakeRect(p[0], p[1], fmax(0, p[2]), fmax(0, p[3]));
		if (!NSEqualRects(f, before)) {
			BOOL ar = [v autoresizesSubviews];
			if (ar) [v setAutoresizesSubviews:NO];
			[v setFrame:f];
			if (ar) [v setAutoresizesSubviews:YES];
			MBInvalidateIn(v, before);
			MBInvalidateIn(v, f);
			if (!NSEqualSizes(f.size, before.size)) [v setNeedsDisplay:YES];
		}
		break;
	}
	case MBPAlpha: [v setAlphaValue:fmin(1, fmax(0, p[0]))]; MBInvalidateIn(v, before); [v setNeedsDisplay:YES]; break;
	case MBPColor:
		v->_uiBackgroundColor = [UIColor colorWithRed:fmin(1, fmax(0, p[0])) green:fmin(1, fmax(0, p[1])) blue:fmin(1, fmax(0, p[2])) alpha:fmin(1, fmax(0, p[3]))];
		[v setNeedsDisplay:YES];
		break;
	case MBPTransform: {
		CGAffineTransform t = {p[0], p[1], p[2], p[3], p[4], p[5]};
		v->_uiTransform = t;
		NSRect r = before;
		MBInvalidateIn(v, NSInsetRect(r, -r.size.width, -r.size.height));
		[v setNeedsDisplay:YES];
		break;
	}
	}
	MBAnimPassThrough = prev;
}

// The on-screen value of `prop` at `now`: model plus each track's remaining difference.
static void MBPresentation(MBAnimRecord *r, int prop, double now, double *out)
{
	int n = MBWidth(prop);
	for (int i = 0; i < n; i++) out[i] = r->model[prop][i];
	for (MBTrack *t in r->tracks) {
		if (t->prop != prop) continue;
		BOOL ended;
		double k = 1 - MBTrackProgress(t, now, &ended);
		if (ended) continue;
		for (int i = 0; i < n; i++) out[i] += t->d[i] * k;
	}
}

// A setter of an involved view: record the track (inside an animation block), store the model,
// let `apply` set the model the normal way, then put the presentation back on screen.
void MBAnimSet(UIView *v, int prop, const double *newv, void (^apply)(void))
{
	MBAnimRecord *r = MBRecord(v, YES);
	int n = MBWidth(prop);
	double oldv[6];
	if (r->has[prop]) memcpy(oldv, r->model[prop], sizeof oldv); else MBValues(v, prop, oldv);
	BOOL same = YES;
	for (int i = 0; i < n; i++) if (fabs(oldv[i] - newv[i]) > 1e-9) same = NO;
	if (MBCapturing() && !same) {
		if (!r->has[prop] && prop == MBPFrame) gFrameTrackViews++;
		MBAddTrack(v, r, prop, oldv, newv, n);
		r->has[prop] = YES;
	}
	if (r->has[prop]) memcpy(r->model[prop], newv, sizeof(double) * n);
	apply();
	if (r->has[prop]) {
		double p[6];
		MBPresentation(r, prop, MBNow(), p);
		MBApplyPresentation(v, prop, p);
	}
}

// The model value while a property animates (getters), else NO.
BOOL MBAnimModel(UIView *v, int prop, double *out)
{
	if (gRecords == nil || (prop == MBPFrame && gFrameTrackViews == 0)) return NO;
	MBAnimRecord *r = [gRecords objectForKey:v];
	if (r == nil || !r->has[prop]) return NO;
	memcpy(out, r->model[prop], sizeof(double) * MBWidth(prop));
	return YES;
}

// --- the frame loop -----------------------------------------------------------------------------
static BOOL gFinishing;
static void MBFinishGroups(BOOL all)
{
	if (gFinishing) return;   // a completion that ends other animations: the loop below picks them up
	gFinishing = YES;
	for (;;) {
	NSMutableArray *ready = [NSMutableArray array];
	for (MBAnimGroup *g in gGroups) if (g->pending <= 0 && !g->done) [ready addObject:g];
	if ([ready count] == 0) break;
	[ready sortUsingComparator:^NSComparisonResult(MBAnimGroup *a, MBAnimGroup *b) {
		if (a->end != b->end) return a->end < b->end ? NSOrderedAscending : NSOrderedDescending;
		return a->seq < b->seq ? NSOrderedAscending : NSOrderedDescending;
	}];
	for (MBAnimGroup *g in ready) {
		if (g->done) continue;
		g->done = YES;
		[gGroups removeObjectIdenticalTo:g];
		if (MBAT()) fprintf(stderr, "[uikit-anim] end #%ld after %.3f s, %ld frames%s\n", (long)g->seq, MBNow() - g->begin, (long)g->frames, g->cancelled ? " (cancelled)" : "");
		if (g->completion) g->completion(!g->cancelled);
	}
	}
	gFinishing = NO;
}

static void MBTick(void)
{
	double now = MBNow();
	NSMutableSet *windows = [NSMutableSet set];
	for (MBAnimGroup *g in gGroups) g->frames++;
	for (UIView *v in [[gRecords keyEnumerator] allObjects]) {
		MBAnimRecord *r = [gRecords objectForKey:v];
		if ([r->tracks count] == 0) continue;
		BOOL touched[MBPCount] = {NO};
		for (MBTrack *t in [r->tracks copy]) {
			touched[t->prop] = YES;
			BOOL ended;
			MBTrackProgress(t, now, &ended);
			if (ended) { [r->tracks removeObjectIdenticalTo:t]; t->group->pending--; if (now > t->group->end) t->group->end = now; }
		}
		for (int prop = 0; prop < MBPCount; prop++) {
			if (!touched[prop]) continue;
			double p[6];
			MBPresentation(r, prop, now, p);
			MBApplyPresentation(v, prop, p);
			if (!MBHasTracks(r, prop)) { r->has[prop] = NO; if (prop == MBPFrame) gFrameTrackViews--; }
		}
		NSWindow *w = [v window];
		if (w) [windows addObject:w];
	}
	// a group whose views were deallocated (their records went with them) still ends on time
	for (MBAnimGroup *g in gGroups) if (g->pending > 0 && now > g->end + 0.25) {
		NSInteger live = 0;
		for (MBAnimRecord *r in [gRecords objectEnumerator]) for (MBTrack *t in r->tracks) if (t->group == g) live++;
		for (MBTrack *t in gCustom) if (t->group == g) live++;
		if (live == 0) g->pending = 0;
	}
	for (MBTrack *t in [gCustom copy]) {
		if ([gCustom indexOfObjectIdenticalTo:t] == NSNotFound) continue; // cancelled by an earlier step
		BOOL ended;
		double p = MBTrackProgress(t, now, &ended);
		UIView *o = t->owner;
		if (o == nil) { [gCustom removeObjectIdenticalTo:t]; t->group->pending--; continue; }
		t->step(p);
		if ([o window]) [windows addObject:[o window]];
		if (ended) { [gCustom removeObjectIdenticalTo:t]; t->group->pending--; if (now > t->group->end) t->group->end = now; }
	}
	for (NSWindow *w in windows) [w displayIfNeeded];
	MBFinishGroups(NO);
	BOOL any = [gCustom count] > 0;
	for (MBAnimRecord *r in [gRecords objectEnumerator]) if ([r->tracks count]) { any = YES; break; }
	if (!any && [gGroups count] == 0) {
		[gLink setPaused:YES];
		if (MBAT()) fprintf(stderr, "[uikit-anim] display link paused\n");
	}
}

@interface MBAnimTicker : NSObject
@end
@implementation MBAnimTicker
+ (void)tick:(CADisplayLink *)l { @autoreleasepool { MBTick(); } }
@end

static void MBStartLink(void)
{
	if (gLink && ![gLink isPaused]) return;
	if (MBAT()) fprintf(stderr, "[uikit-anim] display link running\n");
	if (gLink) { [gLink setPaused:NO]; return; }
	gLink = [CADisplayLink displayLinkWithTarget:[MBAnimTicker class] selector:@selector(tick:)];
	[gLink addToRunLoop:[NSRunLoop mainRunLoop] forMode:NSRunLoopCommonModes];
}

// --- public entry points ------------------------------------------------------------------------
static void MBRunAnimation(NSTimeInterval duration, NSTimeInterval delay, UIViewAnimationOptions o, MBTiming tm,
                           void (^animations)(void), void (^completion)(BOOL))
{
	if (!MBAnimationsAllowed() || (duration <= 0 && delay <= 0) || gCtxDepth >= 15) {
		if (animations) animations();
		MacboxUIKitScheduleUpdate();
		if (completion) { void (^c)(BOOL) = [completion copy]; MacboxUIKitRunSoon(^{ c(YES); }); }
		return;
	}
	if (gGroups == nil) { gGroups = [NSMutableArray array]; gCustom = [NSMutableArray array]; }
	MBAnimGroup *g = [MBAnimGroup new];
	g->completion = [completion copy];
	g->seq = ++gSeq;
	g->begin = MBNow();
	g->end = g->begin + delay + duration;
	[gGroups addObject:g];
	MBAnimContext *c = &gCtx[gCtxDepth++];
	c->duration = duration; c->delay = delay; c->tm = tm;
	c->repeat = (o & UIViewAnimationOptionRepeat) != 0; c->autoreverse = (o & UIViewAnimationOptionAutoreverse) != 0;
	c->group = g;
	@try { if (animations) animations(); }
	@finally { gCtxDepth--; }
	if (MBAT()) fprintf(stderr, "[uikit-anim] begin #%ld duration %.3f delay %.3f, %ld tracks\n", (long)g->seq, duration, delay, (long)g->pending);
	if (g->pending == 0) {
		// nothing animatable changed: the completion still runs, on the next turn
		[gGroups removeObjectIdenticalTo:g];
		g->done = YES;
		if (g->completion) { void (^cc)(BOOL) = g->completion; MacboxUIKitRunSoon(^{ cc(YES); }); }
	} else MBStartLink();
	MacboxUIKitScheduleUpdate();
}

static MBTiming MBTimingFromOptions(UIViewAnimationOptions o)
{
	MBTiming tm = {MBCurveEaseInOut, 1, 0};
	switch ((o >> 16) & 3) { case 1: tm.curve = MBCurveEaseIn; break; case 2: tm.curve = MBCurveEaseOut; break; case 3: tm.curve = MBCurveLinear; break; }
	return tm;
}

// A block called every frame with the progress (for animated scrolling and similar). A new one for
// the same owner and key replaces the old one, whose completion gets finished = NO.
void MBAnimateCustom(UIView *owner, NSString *key, NSTimeInterval duration, BOOL easeOut, void (^step)(double), void (^done)(BOOL))
{
	MBAnimCancelCustom(owner, key);
	if (!MBAnimationsAllowed() || duration <= 0) {
		step(1);
		if (done) { void (^d)(BOOL) = [done copy]; MacboxUIKitRunSoon(^{ d(YES); }); }
		return;
	}
	if (gGroups == nil) { gGroups = [NSMutableArray array]; gCustom = [NSMutableArray array]; }
	MBAnimGroup *g = [MBAnimGroup new];
	g->completion = [done copy];
	g->seq = ++gSeq;
	g->begin = MBNow();
	g->end = g->begin + duration;
	g->pending = 1;
	[gGroups addObject:g];
	MBTrack *t = [MBTrack new];
	t->prop = -1;
	t->start = g->begin; t->duration = duration;
	t->tm.curve = easeOut ? MBCurveEaseOut : MBCurveEaseInOut;
	t->group = g; t->step = [step copy]; t->owner = owner; t->key = [key copy];
	[gCustom addObject:t];
	MBStartLink();
}
void MBAnimCancelCustom(UIView *owner, NSString *key)
{
	for (MBTrack *t in [gCustom copy]) if (t->owner == owner && [t->key isEqual:key]) {
		[gCustom removeObjectIdenticalTo:t];
		t->group->pending--;
		t->group->cancelled = YES;
		t->group->end = MBNow();
	}
	MBFinishGroups(NO);
}

// Ends every animation of `v` now (model values on screen), completions with finished = NO.
void MBAnimRemoveAll(UIView *v)
{
	MBAnimRecord *r = gRecords ? [gRecords objectForKey:v] : nil;
	if (r == nil) return;
	for (MBTrack *t in r->tracks) { t->group->pending--; t->group->cancelled = YES; t->group->end = MBNow(); }
	[r->tracks removeAllObjects];
	for (int prop = 0; prop < MBPCount; prop++) {
		if (!r->has[prop]) continue;
		MBApplyPresentation(v, prop, r->model[prop]);
		r->has[prop] = NO;
		if (prop == MBPFrame) gFrameTrackViews--;
	}
	MBFinishGroups(NO);
}

// =============================================================================================
static IMP gOrigSetAlpha, gOrigAlpha, gOrigSetBG, gOrigBG, gOrigSetTransform, gOrigTransform, gOrigRemoveAllAnimations;
CGFloat MBDrawAlpha = 1;
void *MBDrawAlphaContext;

@interface UIView (MacboxAnimation)
@end
@implementation UIView (MacboxAnimation)

+ (void)load
{
	gNSViewFrame = class_getMethodImplementation([NSView class], @selector(frame));
	Dl_info info;
	if (dladdr((const void *)gNSViewFrame, &info)) gAppKitBase = info.dli_fbase;
	Class nsv = [NSView class];
	gNSViewBounds = class_getMethodImplementation(nsv, @selector(bounds));
	gConvPtTo = class_getMethodImplementation(nsv, @selector(convertPoint:toView:));
	gConvPtFrom = class_getMethodImplementation(nsv, @selector(convertPoint:fromView:));
	gConvRectTo = class_getMethodImplementation(nsv, @selector(convertRect:toView:));
	gConvRectFrom = class_getMethodImplementation(nsv, @selector(convertRect:fromView:));
	// the drawing state of -setUpGState lasts until this view's -unlockFocus
	static IMP origUnlock;
	origUnlock = MBSwizzle(self, @selector(unlockFocus), imp_implementationWithBlock(^(UIView *v) {
		((void (*)(id, SEL))origUnlock)(v, @selector(unlockFocus));
		MBDrawAlphaContext = NULL;
		MBDrawAlpha = 1;
	}));
	gOrigSetAlpha = MBSwizzle(self, @selector(setAlpha:), imp_implementationWithBlock(^(UIView *v, CGFloat a) {
		if (v == MBAnimPassThrough || !MBAnimInvolved(v, MBPAlpha)) {
			((void (*)(id, SEL, CGFloat))gOrigSetAlpha)(v, @selector(setAlpha:), a);
			[[v superview] setNeedsDisplayInRect:[v frame]]; [v setNeedsDisplay:YES]; MacboxUIKitScheduleUpdate();
			return;
		}
		double nv[1] = {a};
		MBAnimSet(v, MBPAlpha, nv, ^{ ((void (*)(id, SEL, CGFloat))gOrigSetAlpha)(v, @selector(setAlpha:), a); });
	}));
	gOrigAlpha = MBSwizzle(self, @selector(alpha), imp_implementationWithBlock(^CGFloat(UIView *v) {
		double m[1];
		if (MBAnimModel(v, MBPAlpha, m)) return m[0];
		return ((CGFloat (*)(id, SEL))gOrigAlpha)(v, @selector(alpha));
	}));
	gOrigSetBG = MBSwizzle(self, @selector(setBackgroundColor:), imp_implementationWithBlock(^(UIView *v, UIColor *c) {
		if (v == MBAnimPassThrough || !MBAnimInvolved(v, MBPColor) || c == nil) {
			if (c == nil) MBAnimRemoveAll(v);
			((void (*)(id, SEL, id))gOrigSetBG)(v, @selector(setBackgroundColor:), c);
			return;
		}
		CGFloat r = 0, g = 0, b = 0, a = 0;
		[c getRed:&r green:&g blue:&b alpha:&a];
		double nv[4] = {r, g, b, a};
		MBAnimSet(v, MBPColor, nv, ^{ ((void (*)(id, SEL, id))gOrigSetBG)(v, @selector(setBackgroundColor:), c); });
		MBAnimRecord *rec = MBRecord(v, NO);
		if (rec && rec->has[MBPColor]) objc_setAssociatedObject(v, @selector(backgroundColor), c, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
	}));
	gOrigBG = MBSwizzle(self, @selector(backgroundColor), imp_implementationWithBlock(^UIColor *(UIView *v) {
		double m[4];
		// while drawing, what is on screen; otherwise the model value
		CGContextRef dc = UIGraphicsGetCurrentContext();
		if ((dc == NULL || dc != MBDrawAlphaContext) && MBAnimModel(v, MBPColor, m)) { UIColor *c = objc_getAssociatedObject(v, @selector(backgroundColor)); if (c) return c; }
		return ((UIColor *(*)(id, SEL))gOrigBG)(v, @selector(backgroundColor));
	}));
	gOrigSetTransform = MBSwizzle(self, @selector(setTransform:), imp_implementationWithBlock(^(UIView *v, CGAffineTransform t) {
		if (v == MBAnimPassThrough || !MBAnimInvolved(v, MBPTransform)) {
			((void (*)(id, SEL, CGAffineTransform))gOrigSetTransform)(v, @selector(setTransform:), t);
			NSRect f = [v frame];
			MBInvalidateIn(v, NSInsetRect(f, -f.size.width, -f.size.height));
			[v setNeedsDisplay:YES]; MacboxUIKitScheduleUpdate();
			return;
		}
		double nv[6] = {t.a, t.b, t.c, t.d, t.tx, t.ty};
		MBAnimSet(v, MBPTransform, nv, ^{ ((void (*)(id, SEL, CGAffineTransform))gOrigSetTransform)(v, @selector(setTransform:), t); });
	}));
	gOrigTransform = MBSwizzle(self, @selector(transform), imp_implementationWithBlock(^CGAffineTransform(UIView *v) {
		double m[6];
		if (MBAnimModel(v, MBPTransform, m)) { CGAffineTransform t = {m[0], m[1], m[2], m[3], m[4], m[5]}; return t; }
		return ((CGAffineTransform (*)(id, SEL))gOrigTransform)(v, @selector(transform));
	}));
}

// -frame is the model value for UIKit and app code, but AppKit itself must see what is drawn:
// Cocotron builds a view's transform to the window (and so where it draws and hit-tests) from
// [view frame]. Callers inside AppKit are told apart by their return address (cached).
static const void *gAppKitBase;
static struct { void *ra; BOOL appkit; } gCallerCache[256];
static BOOL MBCallerIsAppKit(void *ra)
{
	unsigned i = (unsigned)(((uintptr_t)ra >> 3) & 255);
	if (gCallerCache[i].ra == ra) return gCallerCache[i].appkit;
	Dl_info info;
	BOOL appkit = dladdr(ra, &info) && info.dli_fbase == gAppKitBase;
	gCallerCache[i].ra = ra;
	gCallerCache[i].appkit = appkit;
	return appkit;
}
- (NSRect)frame
{
	double m[4];
	if (gFrameTrackViews > 0 && self != MBAnimPassThrough && !MBCallerIsAppKit(__builtin_return_address(0)) && MBAnimModel(self, MBPFrame, m))
		return NSMakeRect(m[0], m[1], m[2], m[3]);
	return ((NSRect (*)(id, SEL))gNSViewFrame)(self, @selector(frame));
}

// -bounds likewise has the model size while the frame size animates (drawing, which happens in the
// view's on-screen size, and AppKit see the on-screen bounds).
static IMP gNSViewBounds;
- (NSRect)bounds
{
	NSRect b = ((NSRect (*)(id, SEL))gNSViewBounds)(self, @selector(bounds));
	double m[4];
	if (gFrameTrackViews > 0 && self != MBAnimPassThrough && !MBCallerIsAppKit(__builtin_return_address(0))) {
		CGContextRef dc = UIGraphicsGetCurrentContext();
		if ((dc == NULL || dc != MBDrawAlphaContext) && MBAnimModel(self, MBPFrame, m)) b.size = NSMakeSize(m[2], m[3]);
	}
	return b;
}

// convertPoint:/convertRect: between views use model frames while frames animate (UIKit converts
// with the model layer's geometry); AppKit's own callers keep the on-screen geometry.
static BOOL MBModelOrigin(NSView *v, NSView **root, CGPoint *off, BOOL *animating)
{
	CGPoint o = CGPointZero;
	NSView *cur = v;
	for (;;) {
		NSView *sup = [cur superview];
		if (sup == nil || ![cur isKindOfClass:[UIView class]] || ![sup isKindOfClass:[UIView class]]) { *root = cur; *off = o; return YES; }
		double m[4];
		NSRect f;
		if (MBAnimModel((UIView *)cur, MBPFrame, m)) { f = NSMakeRect(m[0], m[1], m[2], m[3]); *animating = YES; }
		else f = MBActualFrame((UIView *)cur);
		NSRect b = [cur bounds];
		if (fabs(b.size.width - f.size.width) > 0.5 && !MBAnimModel((UIView *)cur, MBPFrame, m)) return NO; // scaled bounds (zoom)
		o.x += f.origin.x - b.origin.x;
		o.y += f.origin.y - b.origin.y;
		cur = sup;
	}
}
typedef NSPoint (*MBConvPt)(id, SEL, NSPoint, NSView *);
typedef NSRect (*MBConvRect)(id, SEL, NSRect, NSView *);
static IMP gConvPtTo, gConvPtFrom, gConvRectTo, gConvRectFrom;
// Offset to add to a point in `a` to get it in `b` (model geometry); NO when not applicable.
static BOOL MBModelDelta(NSView *a, NSView *b, CGPoint *d)
{
	if (gFrameTrackViews == 0 || b == nil) return NO;
	NSView *ra, *rb; CGPoint oa, ob; BOOL anim = NO;
	if (!MBModelOrigin(a, &ra, &oa, &anim) || !MBModelOrigin(b, &rb, &ob, &anim) || ra != rb || !anim) return NO;
	d->x = oa.x - ob.x; d->y = oa.y - ob.y;
	return YES;
}
- (NSPoint)convertPoint:(NSPoint)p toView:(NSView *)v
{
	CGPoint d;
	if (gFrameTrackViews > 0 && !MBCallerIsAppKit(__builtin_return_address(0)) && MBModelDelta(self, v, &d)) return NSMakePoint(p.x + d.x, p.y + d.y);
	return ((MBConvPt)gConvPtTo)(self, _cmd, p, v);
}
- (NSPoint)convertPoint:(NSPoint)p fromView:(NSView *)v
{
	CGPoint d;
	if (gFrameTrackViews > 0 && !MBCallerIsAppKit(__builtin_return_address(0)) && MBModelDelta(v, self, &d)) return NSMakePoint(p.x + d.x, p.y + d.y);
	return ((MBConvPt)gConvPtFrom)(self, _cmd, p, v);
}
- (NSRect)convertRect:(NSRect)r toView:(NSView *)v
{
	CGPoint d;
	if (gFrameTrackViews > 0 && !MBCallerIsAppKit(__builtin_return_address(0)) && MBModelDelta(self, v, &d)) return NSOffsetRect(r, d.x, d.y);
	return ((MBConvRect)gConvRectTo)(self, _cmd, r, v);
}
- (NSRect)convertRect:(NSRect)r fromView:(NSView *)v
{
	CGPoint d;
	if (gFrameTrackViews > 0 && !MBCallerIsAppKit(__builtin_return_address(0)) && MBModelDelta(v, self, &d)) return NSOffsetRect(r, d.x, d.y);
	return ((MBConvRect)gConvRectFrom)(self, _cmd, r, v);
}

// Effective alpha and the transforms of this view and its ancestors, for this view's drawing.
- (void)setUpGState
{
	CGContextRef c = UIGraphicsGetCurrentContext();
	if (c == NULL) return;
	CGFloat a = 1;
	NSMutableArray *xf = nil;
	for (NSView *v = self; v != nil; v = [v superview]) {
		if (![v isKindOfClass:[UIView class]]) break;
		a *= [v alphaValue];
		CGAffineTransform t = ((UIView *)v)->_uiTransform;
		if (!CGAffineTransformIsIdentity(t)) { if (!xf) xf = [NSMutableArray array]; [xf addObject:v]; }
	}
	MBDrawAlpha = a;
	MBDrawAlphaContext = c;
	CGContextSetAlpha(c, a);
	// farthest transformed ancestor first (see the derivation in README "Animations")
	for (NSInteger i = (NSInteger)[xf count] - 1; i >= 0; i--) {
		UIView *anc = xf[i];
		NSRect b = [anc bounds];
		CGPoint cpt = CGPointMake(NSMidX(b), NSMidY(b));
		CGAffineTransform around = CGAffineTransformConcat(CGAffineTransformConcat(CGAffineTransformMakeTranslation(-cpt.x, -cpt.y), anc->_uiTransform), CGAffineTransformMakeTranslation(cpt.x, cpt.y));
		CGAffineTransform toAnc = CGAffineTransformIdentity;
		if (anc != self) {
			NSPoint o = [self convertPoint:NSZeroPoint toView:anc], px = [self convertPoint:NSMakePoint(1, 0) toView:anc], py = [self convertPoint:NSMakePoint(0, 1) toView:anc];
			toAnc = CGAffineTransformMake(px.x - o.x, px.y - o.y, py.x - o.x, py.y - o.y, o.x, o.y);
		}
		CGAffineTransform m = CGAffineTransformConcat(CGAffineTransformConcat(toAnc, around), CGAffineTransformInvert(toAnc));
		CGContextConcatCTM(c, m);
	}
}

+ (void)animateWithDuration:(NSTimeInterval)d animations:(void (^)(void))a { MBRunAnimation(d, 0, 0, MBTimingFromOptions(0), a, nil); }
+ (void)animateWithDuration:(NSTimeInterval)d animations:(void (^)(void))a completion:(void (^)(BOOL))c { MBRunAnimation(d, 0, 0, MBTimingFromOptions(0), a, c); }
+ (void)animateWithDuration:(NSTimeInterval)d delay:(NSTimeInterval)delay options:(UIViewAnimationOptions)o animations:(void (^)(void))a completion:(void (^)(BOOL))c
{
	MBRunAnimation(d, delay, o, MBTimingFromOptions(o), a, c);
}
+ (void)animateWithDuration:(NSTimeInterval)d delay:(NSTimeInterval)delay usingSpringWithDamping:(CGFloat)damping initialSpringVelocity:(CGFloat)v options:(UIViewAnimationOptions)o animations:(void (^)(void))a completion:(void (^)(BOOL))c
{
	MBTiming tm = {MBCurveSpring, damping, v};
	MBRunAnimation(d, delay, o, tm, a, c);
}
// Transitions: the changes are applied at once; CrossDissolve (and the curls, which are drawn the
// same way) fades the view in, FlipFromLeft/Right/Top/Bottom unfolds it from its centre line.
+ (void)transitionWithView:(UIView *)view duration:(NSTimeInterval)d options:(UIViewAnimationOptions)o animations:(void (^)(void))a completion:(void (^)(BOOL))c
{
	NSUInteger kind = (o >> 20) & 7;
	[UIView performWithoutAnimation:^{ if (a) a(); }];
	MacboxUIKitUpdateNow(view);
	if (kind == 0 || !MBAnimationsAllowed() || d <= 0) { MBRunAnimation(0, 0, 0, MBTimingFromOptions(o), nil, c); return; }
	CGFloat alpha = [view alpha];
	CGAffineTransform t = [view transform];
	BOOL flip = kind == 1 || kind == 2 || kind == 6 || kind == 7; // FlipFromLeft, Right, Top, Bottom
	[UIView performWithoutAnimation:^{
		if (flip) view.transform = CGAffineTransformScale(t, kind <= 2 ? 0.02 : 1, kind <= 2 ? 1 : 0.02);
		else view.alpha = 0;
	}];
	MBRunAnimation(d, 0, o & ~(UIViewAnimationOptions)(7 << 20), MBTimingFromOptions(o), ^{
		if (flip) view.transform = t; else view.alpha = alpha;
	}, c);
}
+ (void)transitionFromView:(UIView *)from toView:(UIView *)to duration:(NSTimeInterval)d options:(UIViewAnimationOptions)o completion:(void (^)(BOOL))c
{
	UIView *sup = (UIView *)[from superview];
	if (sup && [to superview] != sup) { [to setFrame:[from frame]]; [sup addSubview:to positioned:NSWindowAbove relativeTo:from]; }
	[self transitionWithView:to duration:d options:o animations:nil completion:^(BOOL finished) {
		[from removeFromSuperview];
		if (c) c(finished);
	}];
}
+ (void)performWithoutAnimation:(void (^)(void))a { gWithoutAnimation++; @try { if (a) a(); } @finally { gWithoutAnimation--; } }
+ (BOOL)areAnimationsEnabled { return gAnimationsEnabled; }
+ (void)setAnimationsEnabled:(BOOL)e { gAnimationsEnabled = e; }
+ (NSTimeInterval)inheritedAnimationDuration { return gCtxDepth > 0 ? gCtx[gCtxDepth - 1].duration : 0; }
+ (void)animateKeyframesWithDuration:(NSTimeInterval)d delay:(NSTimeInterval)delay options:(NSUInteger)o animations:(void (^)(void))a completion:(void (^)(BOOL))c
{
	// keyframes are run as one animation to their final values
	MBRunAnimation(d, delay, 0, MBTimingFromOptions(0), a, c);
}
+ (void)addKeyframeWithRelativeStartTime:(double)start relativeDuration:(double)dur animations:(void (^)(void))a { if (a) a(); }
@end

// [view.layer removeAllAnimations] ends the view's animations (completion finished = NO).
UIView *MBLayerOwnerView(CALayer *layer); // MacboxUIKitView.m
@interface MBLayerAnimationHook : NSObject
@end
@implementation MBLayerAnimationHook
+ (void)load
{
	if (![CALayer instancesRespondToSelector:@selector(removeAllAnimations)]) return;
	gOrigRemoveAllAnimations = MBSwizzle([CALayer class], @selector(removeAllAnimations), imp_implementationWithBlock(^(CALayer *l) {
		((void (*)(id, SEL))gOrigRemoveAllAnimations)(l, @selector(removeAllAnimations));
		UIView *v = MBLayerOwnerView(l);
		if (v) MBAnimRemoveAll(v);
	}));
}
@end
