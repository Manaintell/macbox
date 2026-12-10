// MacboxUIKitControls.m - compiled INTO UIKit.framework by runtime/uikit/build-uikit.sh.
//
// UISwitch, UISlider, UISegmentedControl, UIStepper, UIActivityIndicatorView and UIProgressView,
// clean-room from Apple's public UIKit documentation. They are UIControls (or UIViews) on the
// touch pipeline in MacboxUIKitTouch.m: a tap toggles a switch, a drag on a slider moves the thumb
// (a tap on the track jumps to that value), a tap selects a segment; each sends
// UIControlEventValueChanged. Sizes follow UIKit's: switch 51x31, slider height 31, segmented
// control height 32. MACBOX_UIKIT_TRACE=controls prints value changes.
#import "MacboxUIKitInternal.h"
#import <UIKit/UISwitch.h>

static void MBTraceValue(id c, NSString *what)
{
	if (MacboxUIKitTrace("controls")) fprintf(stderr, "[uikit-controls] %s %s\n", object_getClassName(c), [what UTF8String]);
}

// =============================================================================================
@implementation UISwitch {
	BOOL _on;
	UIColor *_onTint, *_thumbTint;
}
- (instancetype)initWithFrame:(CGRect)frame
{
	frame.size = CGSizeMake(51, 31); // UISwitch ignores the size it is given
	return [super initWithFrame:frame];
}
- (BOOL)isOn { return _on; }
- (void)setOn:(BOOL)on { _on = on; [self setNeedsDisplay:YES]; }
- (void)setOn:(BOOL)on animated:(BOOL)a { [self setOn:on]; }
- (UIColor *)onTintColor { return _onTint; }
- (void)setOnTintColor:(UIColor *)c { _onTint = c; [self setNeedsDisplay:YES]; }
- (UIColor *)thumbTintColor { return _thumbTint; }
- (void)setThumbTintColor:(UIColor *)c { _thumbTint = c; [self setNeedsDisplay:YES]; }
- (CGSize)intrinsicContentSize { return CGSizeMake(51, 31); }
- (CGSize)sizeThatFits:(CGSize)s { return CGSizeMake(51, 31); }
- (void)setFrame:(NSRect)f { f.size = NSMakeSize(51, 31); [super setFrame:f]; }
- (void)drawRect:(NSRect)r
{
	CGContextRef c = UIGraphicsGetCurrentContext();
	CGRect b = CGRectMake(0, 0, 51, 31);
	UIColor *track = _on ? (_onTint ?: [UIColor systemGreenColor]) : [UIColor colorWithWhite:0.9 alpha:1];
	if (![self isEnabled]) track = [track colorWithAlphaComponent:0.5];
	MBFillRoundedRect(c, b, 15.5, track);
	CGRect thumb = CGRectMake(_on ? 22 : 2, 2, 27, 27);
	MBSetFill(c, [UIColor colorWithWhite:0 alpha:0.12]);
	CGContextFillEllipseInRect(c, CGRectOffset(thumb, 0, 1));
	MBSetFill(c, _thumbTint ?: [UIColor whiteColor]);
	CGContextFillEllipseInRect(c, thumb);
}
- (void)endTrackingWithTouch:(UITouch *)t withEvent:(UIEvent *)e
{
	if (![self isTouchInside]) return;
	[self setOn:!_on];
	MBTraceValue(self, _on ? @"on" : @"off");
	[self sendActionsForControlEvents:UIControlEventValueChanged];
}
@end

// =============================================================================================
@implementation UISlider {
	float _value, _min, _max;
	BOOL _discrete;
	UIColor *_minTint, *_maxTint, *_thumbTint;
}
- (instancetype)initWithFrame:(CGRect)frame
{
	if (frame.size.height < 31) frame.size.height = 31;
	self = [super initWithFrame:frame];
	if (self) { _max = 1; }
	return self;
}
- (float)value { return _value; }
- (void)setValue:(float)v { _value = fminf(fmaxf(v, _min), _max); [self setNeedsDisplay:YES]; }
- (void)setValue:(float)v animated:(BOOL)a { [self setValue:v]; }
- (float)minimumValue { return _min; }
- (void)setMinimumValue:(float)v { _min = v; if (_max < _min) _max = _min; [self setValue:_value]; }
- (float)maximumValue { return _max; }
- (void)setMaximumValue:(float)v { _max = v; if (_min > _max) _min = _max; [self setValue:_value]; }
- (BOOL)isContinuous { return !_discrete; }
- (void)setContinuous:(BOOL)c { _discrete = !c; }
- (UIColor *)minimumTrackTintColor { return _minTint; }
- (void)setMinimumTrackTintColor:(UIColor *)c { _minTint = c; [self setNeedsDisplay:YES]; }
- (UIColor *)maximumTrackTintColor { return _maxTint; }
- (void)setMaximumTrackTintColor:(UIColor *)c { _maxTint = c; [self setNeedsDisplay:YES]; }
- (UIColor *)thumbTintColor { return _thumbTint; }
- (void)setThumbTintColor:(UIColor *)c { _thumbTint = c; [self setNeedsDisplay:YES]; }
- (CGSize)intrinsicContentSize { return CGSizeMake(UIViewNoIntrinsicMetric, 31); }
- (CGFloat)macbox_x:(float)v { CGFloat w = [self bounds].size.width - 28; return 14 + (_max > _min ? (v - _min) / (_max - _min) : 0) * w; }
- (void)drawRect:(NSRect)r
{
	CGContextRef c = UIGraphicsGetCurrentContext();
	NSRect b = [self bounds];
	CGFloat cy = floor(b.size.height / 2), x = [self macbox_x:_value];
	MBFillRoundedRect(c, CGRectMake(2, cy - 2, b.size.width - 4, 4), 2, _maxTint ?: [UIColor colorWithWhite:0.85 alpha:1]);
	MBFillRoundedRect(c, CGRectMake(2, cy - 2, x - 2, 4), 2, _minTint ?: MBTintColor(self));
	CGRect thumb = CGRectMake(x - 13.5, cy - 13.5, 27, 27);
	MBSetFill(c, [UIColor colorWithWhite:0 alpha:0.15]);
	CGContextFillEllipseInRect(c, CGRectOffset(thumb, 0, 1));
	MBSetFill(c, _thumbTint ?: [UIColor whiteColor]);
	CGContextFillEllipseInRect(c, thumb);
}
- (void)macbox_track:(UITouch *)t
{
	CGFloat w = [self bounds].size.width - 28, x = [t locationInView:self].x - 14;
	float v = _min + (w > 0 ? fmax(0, fmin(1, x / w)) : 0) * (_max - _min);
	if (v == _value) return;
	[self setValue:v];
	MBTraceValue(self, [NSString stringWithFormat:@"%.3f", _value]);
	if (!_discrete) [self sendActionsForControlEvents:UIControlEventValueChanged];
}
- (BOOL)beginTrackingWithTouch:(UITouch *)t withEvent:(UIEvent *)e { [self macbox_track:t]; return YES; }
- (BOOL)continueTrackingWithTouch:(UITouch *)t withEvent:(UIEvent *)e { [self macbox_track:t]; return YES; }
- (void)endTrackingWithTouch:(UITouch *)t withEvent:(UIEvent *)e { [self macbox_track:t]; if (_discrete) [self sendActionsForControlEvents:UIControlEventValueChanged]; }
// a slider keeps tracking when the finger leaves it vertically
- (BOOL)pointInside:(CGPoint)p withEvent:(UIEvent *)e { return NSPointInRect(p, NSInsetRect([self bounds], -10, -10)); }
@end

// =============================================================================================
@implementation UISegmentedControl {
	NSMutableArray *_titles;
	NSMutableSet *_disabled;
	NSInteger _selected;
	BOOL _momentary;
	UIColor *_selTint;
	NSInteger _pressed;
}
- (instancetype)initWithFrame:(CGRect)frame
{
	self = [super initWithFrame:frame];
	if (self) { _titles = [NSMutableArray array]; _disabled = [NSMutableSet set]; _selected = -1; _pressed = -1; }
	return self;
}
- (instancetype)initWithItems:(NSArray *)items
{
	self = [self initWithFrame:CGRectZero];
	if (self) {
		for (id it in items) [_titles addObject:[it isKindOfClass:[NSString class]] ? it : @""];
		NSRect f = [self frame]; f.size = [self intrinsicContentSize]; [self setFrame:f];
	}
	return self;
}
- (NSUInteger)numberOfSegments { return [_titles count]; }
- (NSInteger)selectedSegmentIndex { return _selected; }
- (void)setSelectedSegmentIndex:(NSInteger)i { _selected = (i >= 0 && i < (NSInteger)[_titles count]) ? i : -1; [self setNeedsDisplay:YES]; }
- (BOOL)isMomentary { return _momentary; }
- (void)setMomentary:(BOOL)m { _momentary = m; }
- (UIColor *)selectedSegmentTintColor { return _selTint; }
- (void)setSelectedSegmentTintColor:(UIColor *)c { _selTint = c; [self setNeedsDisplay:YES]; }
- (void)insertSegmentWithTitle:(NSString *)t atIndex:(NSUInteger)i animated:(BOOL)a
{
	if (i > [_titles count]) i = [_titles count];
	[_titles insertObject:t ?: @"" atIndex:i];
	if (_selected >= (NSInteger)i) _selected++;
	[self invalidateIntrinsicContentSize]; [self setNeedsDisplay:YES];
}
- (void)removeSegmentAtIndex:(NSUInteger)i animated:(BOOL)a
{
	if (i >= [_titles count]) return;
	[_titles removeObjectAtIndex:i];
	if (_selected == (NSInteger)i) _selected = -1; else if (_selected > (NSInteger)i) _selected--;
	[self invalidateIntrinsicContentSize]; [self setNeedsDisplay:YES];
}
- (void)removeAllSegments { [_titles removeAllObjects]; _selected = -1; [self setNeedsDisplay:YES]; }
- (void)setTitle:(NSString *)t forSegmentAtIndex:(NSUInteger)i { if (i < [_titles count]) { _titles[i] = t ?: @""; [self setNeedsDisplay:YES]; } }
- (NSString *)titleForSegmentAtIndex:(NSUInteger)i { return i < [_titles count] ? _titles[i] : nil; }
- (void)setEnabled:(BOOL)e forSegmentAtIndex:(NSUInteger)i { if (e) [_disabled removeObject:@(i)]; else [_disabled addObject:@(i)]; [self setNeedsDisplay:YES]; }
- (BOOL)isEnabledForSegmentAtIndex:(NSUInteger)i { return ![_disabled containsObject:@(i)]; }
- (CGSize)intrinsicContentSize
{
	CGFloat w = 0;
	UIFont *f = [UIFont systemFontOfSize:13];
	for (NSString *t in _titles) w = fmax(w, MBTextSize(t, f).width + 24);
	return CGSizeMake(ceil(w * [_titles count]), 32);
}
- (NSInteger)macbox_segmentAt:(CGPoint)p
{
	NSUInteger n = [_titles count];
	if (n == 0) return -1;
	NSInteger i = (NSInteger)floor(p.x / ([self bounds].size.width / n));
	return i >= 0 && i < (NSInteger)n ? i : -1;
}
- (void)drawRect:(NSRect)r
{
	CGContextRef c = UIGraphicsGetCurrentContext();
	NSRect b = [self bounds];
	NSUInteger n = [_titles count];
	MBFillRoundedRect(c, b, 8, [UIColor colorWithRed:118 / 255.0 green:118 / 255.0 blue:128 / 255.0 alpha:0.12]);
	if (n == 0) return;
	CGFloat sw = b.size.width / n;
	UIFont *f = [UIFont systemFontOfSize:13], *bf = [UIFont boldSystemFontOfSize:13];
	for (NSUInteger i = 0; i < n; i++) {
		CGRect seg = CGRectMake(i * sw, 0, sw, b.size.height);
		BOOL sel = (NSInteger)i == _selected || (NSInteger)i == _pressed;
		if (sel) MBFillRoundedRect(c, CGRectInset(seg, 2, 2), 7, _selTint ?: [UIColor whiteColor]);
		else if (i > 0 && (NSInteger)i != _selected + 1) { MBSetFill(c, [UIColor colorWithWhite:0.75 alpha:1]); CGContextFillRect(c, CGRectMake(i * sw, 8, 1, b.size.height - 16)); }
		NSString *t = MBTruncate(_titles[i], sel ? bf : f, sw - 8);
		CGSize s = MBTextSize(t, sel ? bf : f);
		UIColor *color = [self isEnabledForSegmentAtIndex:i] && [self isEnabled] ? [UIColor blackColor] : [UIColor colorWithWhite:0.6 alpha:1];
		MBDrawText(t, sel ? bf : f, color, CGPointMake(seg.origin.x + floor((sw - s.width) / 2), floor((b.size.height - s.height) / 2)));
	}
}
- (BOOL)beginTrackingWithTouch:(UITouch *)t withEvent:(UIEvent *)e { _pressed = [self macbox_segmentAt:[t locationInView:self]]; [self setNeedsDisplay:YES]; return YES; }
- (void)endTrackingWithTouch:(UITouch *)t withEvent:(UIEvent *)e
{
	NSInteger i = [self macbox_segmentAt:[t locationInView:self]];
	_pressed = -1;
	if ([self isTouchInside] && i >= 0 && [self isEnabledForSegmentAtIndex:i] && (i != _selected || _momentary)) {
		_selected = _momentary ? -1 : i;
		MBTraceValue(self, [NSString stringWithFormat:@"segment %ld", (long)i]);
		[self sendActionsForControlEvents:UIControlEventValueChanged];
	}
	[self setNeedsDisplay:YES];
}
- (void)cancelTrackingWithEvent:(UIEvent *)e { _pressed = -1; [self setNeedsDisplay:YES]; }
@end

// =============================================================================================
@implementation UIStepper {
	double _value, _min, _max, _step;
	BOOL _wraps, _noRepeat, _discrete;
}
- (instancetype)initWithFrame:(CGRect)frame
{
	frame.size = CGSizeMake(94, 32);
	self = [super initWithFrame:frame];
	if (self) { _max = 100; _step = 1; }
	return self;
}
- (double)value { return _value; }
- (void)setValue:(double)v { _value = fmin(fmax(v, _min), _max); [self setNeedsDisplay:YES]; }
- (double)minimumValue { return _min; }
- (void)setMinimumValue:(double)v { _min = v; [self setValue:_value]; }
- (double)maximumValue { return _max; }
- (void)setMaximumValue:(double)v { _max = v; [self setValue:_value]; }
- (double)stepValue { return _step; }
- (void)setStepValue:(double)v { if (v > 0) _step = v; }
- (BOOL)wraps { return _wraps; }
- (void)setWraps:(BOOL)w { _wraps = w; }
- (BOOL)autorepeat { return !_noRepeat; }
- (void)setAutorepeat:(BOOL)a { _noRepeat = !a; }
- (BOOL)isContinuous { return !_discrete; }
- (void)setContinuous:(BOOL)c { _discrete = !c; }
- (CGSize)intrinsicContentSize { return CGSizeMake(94, 32); }
- (void)drawRect:(NSRect)r
{
	CGContextRef c = UIGraphicsGetCurrentContext();
	NSRect b = [self bounds];
	MBFillRoundedRect(c, b, 8, [UIColor colorWithRed:118 / 255.0 green:118 / 255.0 blue:128 / 255.0 alpha:0.12]);
	MBSetFill(c, [UIColor colorWithWhite:0.75 alpha:1]);
	CGContextFillRect(c, CGRectMake(floor(b.size.width / 2), 8, 1, b.size.height - 16));
	MBSetStroke(c, [UIColor blackColor]);
	CGContextSetLineWidth(c, 2);
	CGFloat cy = floor(b.size.height / 2), q = b.size.width / 4;
	CGContextBeginPath(c);
	CGContextMoveToPoint(c, q - 7, cy); CGContextAddLineToPoint(c, q + 7, cy);
	CGContextMoveToPoint(c, 3 * q - 7, cy); CGContextAddLineToPoint(c, 3 * q + 7, cy);
	CGContextMoveToPoint(c, 3 * q, cy - 7); CGContextAddLineToPoint(c, 3 * q, cy + 7);
	CGContextStrokePath(c);
}
- (void)endTrackingWithTouch:(UITouch *)t withEvent:(UIEvent *)e
{
	if (![self isTouchInside]) return;
	BOOL plus = [t locationInView:self].x > [self bounds].size.width / 2;
	double v = _value + (plus ? _step : -_step);
	if (_wraps) { if (v > _max) v = _min; if (v < _min) v = _max; }
	[self setValue:v];
	MBTraceValue(self, [NSString stringWithFormat:@"%g", _value]);
	[self sendActionsForControlEvents:UIControlEventValueChanged];
}
@end

// =============================================================================================
@implementation UIActivityIndicatorView {
	UIActivityIndicatorViewStyle _style;
	BOOL _animating, _showWhenStopped;
	UIColor *_color;
}
- (instancetype)initWithActivityIndicatorStyle:(UIActivityIndicatorViewStyle)style
{
	BOOL large = style == UIActivityIndicatorViewStyleLarge || style == UIActivityIndicatorViewStyleWhiteLarge;
	self = [self initWithFrame:CGRectMake(0, 0, large ? 37 : 20, large ? 37 : 20)];
	if (self) _style = style;
	return self;
}
- (instancetype)initWithFrame:(CGRect)frame
{
	self = [super initWithFrame:frame];
	if (self) { _style = UIActivityIndicatorViewStyleMedium; [self setHidden:YES]; [self setUserInteractionEnabled:NO]; }
	return self;
}
- (UIActivityIndicatorViewStyle)activityIndicatorViewStyle { return _style; }
- (void)setActivityIndicatorViewStyle:(UIActivityIndicatorViewStyle)s { _style = s; [self invalidateIntrinsicContentSize]; [self setNeedsDisplay:YES]; }
- (BOOL)hidesWhenStopped { return !_showWhenStopped; }
- (void)setHidesWhenStopped:(BOOL)h { _showWhenStopped = !h; [self setHidden:!_animating && h]; }
- (UIColor *)color { return _color; }
- (void)setColor:(UIColor *)c { _color = c; [self setNeedsDisplay:YES]; }
- (void)startAnimating { _animating = YES; [self setHidden:NO]; [self setNeedsDisplay:YES]; }
- (void)stopAnimating { _animating = NO; if (!_showWhenStopped) [self setHidden:YES]; [self setNeedsDisplay:YES]; }
- (BOOL)isAnimating { return _animating; }
- (CGSize)intrinsicContentSize
{
	BOOL large = _style == UIActivityIndicatorViewStyleLarge || _style == UIActivityIndicatorViewStyleWhiteLarge;
	return CGSizeMake(large ? 37 : 20, large ? 37 : 20);
}
- (void)drawRect:(NSRect)r
{
	// a still frame of the spinner: 8 spokes fading round the circle
	CGContextRef c = UIGraphicsGetCurrentContext();
	NSRect b = [self bounds];
	CGFloat cx = NSMidX(b), cy = NSMidY(b), rad = fmin(b.size.width, b.size.height) / 2;
	UIColor *base = _color ?: (_style == UIActivityIndicatorViewStyleWhite || _style == UIActivityIndicatorViewStyleWhiteLarge ? [UIColor whiteColor] : [UIColor grayColor]);
	CGContextSetLineWidth(c, rad > 12 ? 3 : 2);
	CGContextSetLineCap(c, kCGLineCapRound);
	for (int i = 0; i < 8; i++) {
		double a = i * M_PI / 4;
		MBSetStroke(c, [base colorWithAlphaComponent:0.25 + 0.75 * i / 7.0]);
		CGContextBeginPath(c);
		CGContextMoveToPoint(c, cx + cos(a) * rad * 0.45, cy + sin(a) * rad * 0.45);
		CGContextAddLineToPoint(c, cx + cos(a) * rad * 0.9, cy + sin(a) * rad * 0.9);
		CGContextStrokePath(c);
	}
}
@end

// =============================================================================================
@implementation UIProgressView {
	UIProgressViewStyle _style;
	float _progress;
	UIColor *_tint, *_track;
}
- (instancetype)initWithProgressViewStyle:(UIProgressViewStyle)s { self = [self initWithFrame:CGRectMake(0, 0, 150, 4)]; if (self) _style = s; return self; }
- (UIProgressViewStyle)progressViewStyle { return _style; }
- (void)setProgressViewStyle:(UIProgressViewStyle)s { _style = s; }
- (float)progress { return _progress; }
- (void)setProgress:(float)p { _progress = fminf(fmaxf(p, 0), 1); [self setNeedsDisplay:YES]; }
- (void)setProgress:(float)p animated:(BOOL)a { [self setProgress:p]; }
- (UIColor *)progressTintColor { return _tint; }
- (void)setProgressTintColor:(UIColor *)c { _tint = c; [self setNeedsDisplay:YES]; }
- (UIColor *)trackTintColor { return _track; }
- (void)setTrackTintColor:(UIColor *)c { _track = c; [self setNeedsDisplay:YES]; }
- (CGSize)intrinsicContentSize { return CGSizeMake(UIViewNoIntrinsicMetric, 4); }
- (void)drawRect:(NSRect)r
{
	CGContextRef c = UIGraphicsGetCurrentContext();
	NSRect b = [self bounds];
	MBFillRoundedRect(c, b, 2, _track ?: [UIColor colorWithWhite:0.9 alpha:1]);
	MBFillRoundedRect(c, CGRectMake(0, 0, b.size.width * _progress, b.size.height), 2, _tint ?: MBTintColor(self));
}
@end
