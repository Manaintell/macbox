// MacboxUIKitText.m - compiled INTO UIKit.framework by runtime/uikit/build-uikit.sh.
//
// UITextField and UITextView for Darling's UIKit (0f49f030), clean-room from Apple's public UIKit
// documentation. Both draw their own text (no NSTextField) and take X11 key events as AppKit
// -keyDown: on the window's first responder:
//   - printable characters are inserted at the caret (X applies shift: "aB1 " arrives as typed);
//   - BackSpace (0x08) deletes backward, Delete (0x7f / U+F728) forward, Left/Right/Home/End move
//     the caret, Return calls textFieldShouldReturn: and sends EditingDidEndOnExit (a text view
//     inserts a newline), Tab moves to the next text input in the window (shift+Tab: previous);
//   - every change goes through textField:shouldChangeCharactersInRange:replacementString: (or
//     textView:shouldChangeTextInRange:replacementText:), then sends EditingChanged and posts
//     UITextFieldTextDidChangeNotification (or calls textViewDidChange:).
// First responder. UIKit's -becomeFirstResponder is a request; AppKit's is the callback that
// -[NSWindow makeFirstResponder:] makes. NSWindow -makeFirstResponder: is wrapped so these classes
// can tell the two apart (MBMakingFirstResponder), which keeps begin/end editing, the delegate
// calls and the keyboard notifications in UIKit's order without recursion. Tapping a field
// focuses it; tapping elsewhere does not end editing (as in UIKit: apps call endEditing: or
// resignFirstResponder). There is no on-screen keyboard: UIKeyboardWill/DidShow/Hide are posted
// with a zero-height keyboard frame at the bottom of the screen.
// MACBOX_UIKIT_TRACE=text prints focus changes and every edit.
#import "MacboxUIKitInternal.h"
#import <UIKit/UITextField.h>
#import <UIKit/UIKeyboardNotifications.h>
#import <AppKit/NSEvent.h>

NSNotificationName const UITextFieldTextDidBeginEditingNotification = @"UITextFieldTextDidBeginEditingNotification";
NSNotificationName const UITextFieldTextDidEndEditingNotification = @"UITextFieldTextDidEndEditingNotification";
NSNotificationName const UITextFieldTextDidChangeNotification = @"UITextFieldTextDidChangeNotification";
NSNotificationName const UITextViewTextDidBeginEditingNotification = @"UITextViewTextDidBeginEditingNotification";
NSNotificationName const UITextViewTextDidChangeNotification = @"UITextViewTextDidChangeNotification";
NSNotificationName const UITextViewTextDidEndEditingNotification = @"UITextViewTextDidEndEditingNotification";

int MBMakingFirstResponder;
static IMP gOrigMakeFR;
static int gEditingCount; // text inputs currently editing (keyboard "shown")

static BOOL MBTraceText(void) { return MacboxUIKitTrace("text"); }

@interface MBTextHooks : NSObject
@end
@implementation MBTextHooks
+ (void)load
{
	gOrigMakeFR = MBSwizzle([NSWindow class], @selector(makeFirstResponder:), imp_implementationWithBlock(^BOOL(NSWindow *w, NSResponder *r) {
		MBMakingFirstResponder++;
		BOOL ok = NO;
		@try { ok = ((BOOL (*)(id, SEL, id))gOrigMakeFR)(w, @selector(makeFirstResponder:), r); }
		@finally { MBMakingFirstResponder--; }
		return ok;
	}));
}
@end

static void MBKeyboardNote(NSString *name, UIView *v)
{
	CGRect s = [[UIScreen mainScreen] bounds];
	NSValue *frame = [NSValue valueWithRect:NSMakeRect(0, s.size.height, s.size.width, 0)];
	[[NSNotificationCenter defaultCenter] postNotificationName:name object:nil userInfo:@{
		UIKeyboardFrameBeginUserInfoKey: frame, UIKeyboardFrameEndUserInfoKey: frame,
		UIKeyboardAnimationDurationUserInfoKey: @0.25, UIKeyboardAnimationCurveUserInfoKey: @7, UIKeyboardIsLocalUserInfoKey: @YES }];
}
static void MBKeyboardShow(UIView *v)
{
	if (gEditingCount++ > 0) return;
	MBKeyboardNote(UIKeyboardWillShowNotification, v);
	MBKeyboardNote(UIKeyboardDidShowNotification, v);
}
static void MBKeyboardHide(UIView *v)
{
	if (gEditingCount > 0) gEditingCount--;
	// focus moving to another field begins it right after this one ends: hide only if none did
	MacboxUIKitRunSoon(^{
		if (gEditingCount > 0) return;
		MBKeyboardNote(UIKeyboardWillHideNotification, v);
		MBKeyboardNote(UIKeyboardDidHideNotification, v);
	});
}

// The text inputs of a window in reading order (top to bottom, then left to right).
static NSArray *MBTextInputs(UIView *root)
{
	NSMutableArray *out = [NSMutableArray array];
	NSMutableArray *stack = [NSMutableArray arrayWithObject:root];
	while ([stack count]) {
		NSView *v = [stack lastObject]; [stack removeLastObject];
		if ([v isHidden]) continue;
		if ([v isKindOfClass:[UITextField class]] && [(UITextField *)v isEnabled]) [out addObject:v];
		else if ([v isKindOfClass:[UITextView class]] && [(UITextView *)v isEditable]) [out addObject:v];
		for (NSView *s in [v subviews]) [stack addObject:s];
	}
	[out sortUsingComparator:^NSComparisonResult(NSView *a, NSView *b) {
		NSPoint pa = [a convertPoint:NSZeroPoint toView:nil], pb = [b convertPoint:NSZeroPoint toView:nil];
		// window base coordinates: larger y is higher on screen
		if (fabs(pa.y - pb.y) > 2) return pa.y > pb.y ? NSOrderedAscending : NSOrderedDescending;
		return pa.x < pb.x ? NSOrderedAscending : (pa.x > pb.x ? NSOrderedDescending : NSOrderedSame);
	}];
	return out;
}
static void MBFocusNext(UIView *from, BOOL backwards)
{
	UIView *root = MBWindowOf(from);
	NSArray *all = root ? MBTextInputs(root) : @[];
	NSUInteger i = [all indexOfObjectIdenticalTo:from];
	if ([all count] < 2 || i == NSNotFound) return;
	UIView *next = all[(i + (backwards ? [all count] - 1 : 1)) % [all count]];
	[next becomeFirstResponder];
}

// Key classification shared by both classes.
typedef NS_ENUM(int, MBKey) { MBKeyNone, MBKeyText, MBKeyBackspace, MBKeyDelete, MBKeyReturn, MBKeyTab, MBKeyBackTab,
	MBKeyLeft, MBKeyRight, MBKeyUp, MBKeyDown, MBKeyHome, MBKeyEnd, MBKeyEscape };
static MBKey MBClassify(NSEvent *e, NSString **text)
{
	NSString *chars = [e characters], *ign = [e charactersIgnoringModifiers];
	unichar c = [chars length] ? [chars characterAtIndex:0] : 0;
	unichar ci = [ign length] ? [ign characterAtIndex:0] : 0;
	NSUInteger mods = [e modifierFlags];
	if (ci == 0xF702 || c == 0xF702) return MBKeyLeft;
	if (ci == 0xF703 || c == 0xF703) return MBKeyRight;
	if (ci == 0xF700 || c == 0xF700) return MBKeyUp;
	if (ci == 0xF701 || c == 0xF701) return MBKeyDown;
	if (ci == 0xF729 || c == 0xF729) return MBKeyHome;
	if (ci == 0xF72B || c == 0xF72B) return MBKeyEnd;
	if (ci == 0xF728 || ([e keyCode] == 117 && c == 0x7F)) return MBKeyDelete;
	if (c == 0x08 || c == 0x7F) return MBKeyBackspace;
	if (c == 0x0D || c == 0x03 || c == 0x0A) return MBKeyReturn;
	if (c == 0x09) return (mods & NSShiftKeyMask) ? MBKeyBackTab : MBKeyTab;
	if (c == 0x19) return MBKeyBackTab;
	if (c == 0x1B) return MBKeyEscape;
	if (c >= 0x20 && !(c >= 0xF700 && c <= 0xF8FF) && !(mods & (NSControlKeyMask | NSCommandKeyMask))) { *text = chars; return MBKeyText; }
	return MBKeyNone;
}

// =============================================================================================
@implementation UITextField {
	NSMutableString *_text;
	NSString *_placeholder;
	NSAttributedString *_attrPlaceholder;
	UIColor *_textColor;
	UIFont *_font;
	NSTextAlignment _alignment;
	UITextBorderStyle _border;
	BOOL _clearsOnBegin, _adjusts, _editing, _requesting, _secure, _enablesReturn;
	CGFloat _minFont;
	__weak id<UITextFieldDelegate> _delegate;
	UITextFieldViewMode _clearMode, _leftMode, _rightMode;
	UIView *_leftView, *_rightView, *_inputView, *_accessory;
	NSInteger _caret;
	UITextAutocapitalizationType _autocap;
	UITextAutocorrectionType _autocorrect;
	UITextSpellCheckingType _spell;
	UIKeyboardType _kbType;
	UIKeyboardAppearance _kbAppearance;
	UIReturnKeyType _returnType;
	NSString *_contentType;
	CGFloat _scrollX;
}

- (instancetype)initWithFrame:(CGRect)frame
{
	self = [super initWithFrame:frame];
	if (self) {
		_text = [NSMutableString string];
		_font = [UIFont systemFontOfSize:17];
		_textColor = [UIColor blackColor];
		_alignment = NSTextAlignmentLeft;
	}
	return self;
}

// --- properties -------------------------------------------------------------------------------
- (NSString *)text { return [_text copy]; }
- (void)setText:(NSString *)t
{
	[_text setString:t ?: @""];
	_caret = [_text length];
	[self invalidateIntrinsicContentSize];
	[self setNeedsDisplay:YES];
}
- (NSAttributedString *)attributedText { return [[NSAttributedString alloc] initWithString:[self text]]; }
- (void)setAttributedText:(NSAttributedString *)a { [self setText:[a string]]; }
- (UIColor *)textColor { return _textColor; }
- (void)setTextColor:(UIColor *)c { _textColor = c ?: [UIColor blackColor]; [self setNeedsDisplay:YES]; }
- (UIFont *)font { return _font; }
- (void)setFont:(UIFont *)f { _font = f ?: [UIFont systemFontOfSize:17]; [self invalidateIntrinsicContentSize]; [self setNeedsDisplay:YES]; }
- (NSTextAlignment)textAlignment { return _alignment; }
- (void)setTextAlignment:(NSTextAlignment)a { _alignment = a; [self setNeedsDisplay:YES]; }
- (UITextBorderStyle)borderStyle { return _border; }
- (void)setBorderStyle:(UITextBorderStyle)b { _border = b; [self invalidateIntrinsicContentSize]; [self setNeedsDisplay:YES]; }
- (NSString *)placeholder { return _placeholder ?: [_attrPlaceholder string]; }
- (void)setPlaceholder:(NSString *)p { _placeholder = [p copy]; [self invalidateIntrinsicContentSize]; [self setNeedsDisplay:YES]; }
- (NSAttributedString *)attributedPlaceholder { return _attrPlaceholder ?: (_placeholder ? [[NSAttributedString alloc] initWithString:_placeholder] : nil); }
- (void)setAttributedPlaceholder:(NSAttributedString *)a { _attrPlaceholder = [a copy]; _placeholder = [a string]; [self setNeedsDisplay:YES]; }
- (BOOL)clearsOnBeginEditing { return _clearsOnBegin; }
- (void)setClearsOnBeginEditing:(BOOL)v { _clearsOnBegin = v; }
- (BOOL)adjustsFontSizeToFitWidth { return _adjusts; }
- (void)setAdjustsFontSizeToFitWidth:(BOOL)v { _adjusts = v; }
- (CGFloat)minimumFontSize { return _minFont; }
- (void)setMinimumFontSize:(CGFloat)v { _minFont = v; }
- (id<UITextFieldDelegate>)delegate { return _delegate; }
- (void)setDelegate:(id<UITextFieldDelegate>)d { _delegate = d; }
- (BOOL)isEditing { return _editing; }
- (UITextFieldViewMode)clearButtonMode { return _clearMode; }
- (void)setClearButtonMode:(UITextFieldViewMode)m { _clearMode = m; [self setNeedsDisplay:YES]; }
- (UIView *)leftView { return _leftView; }
- (void)setLeftView:(UIView *)v { [_leftView removeFromSuperview]; _leftView = v; [self setNeedsLayout]; }
- (UITextFieldViewMode)leftViewMode { return _leftMode; }
- (void)setLeftViewMode:(UITextFieldViewMode)m { _leftMode = m; [self setNeedsLayout]; }
- (UIView *)rightView { return _rightView; }
- (void)setRightView:(UIView *)v { [_rightView removeFromSuperview]; _rightView = v; [self setNeedsLayout]; }
- (UITextFieldViewMode)rightViewMode { return _rightMode; }
- (void)setRightViewMode:(UITextFieldViewMode)m { _rightMode = m; [self setNeedsLayout]; }
- (UIView *)inputView { return _inputView; }
- (void)setInputView:(UIView *)v { _inputView = v; }
- (UIView *)inputAccessoryView { return _accessory; }
- (void)setInputAccessoryView:(UIView *)v { _accessory = v; }
- (UITextAutocapitalizationType)autocapitalizationType { return _autocap; }
- (void)setAutocapitalizationType:(UITextAutocapitalizationType)t { _autocap = t; }
- (UITextAutocorrectionType)autocorrectionType { return _autocorrect; }
- (void)setAutocorrectionType:(UITextAutocorrectionType)t { _autocorrect = t; }
- (UITextSpellCheckingType)spellCheckingType { return _spell; }
- (void)setSpellCheckingType:(UITextSpellCheckingType)t { _spell = t; }
- (UIKeyboardType)keyboardType { return _kbType; }
- (void)setKeyboardType:(UIKeyboardType)t { _kbType = t; }
- (UIKeyboardAppearance)keyboardAppearance { return _kbAppearance; }
- (void)setKeyboardAppearance:(UIKeyboardAppearance)a { _kbAppearance = a; }
- (UIReturnKeyType)returnKeyType { return _returnType; }
- (void)setReturnKeyType:(UIReturnKeyType)t { _returnType = t; }
- (BOOL)enablesReturnKeyAutomatically { return _enablesReturn; }
- (void)setEnablesReturnKeyAutomatically:(BOOL)v { _enablesReturn = v; }
- (BOOL)isSecureTextEntry { return _secure; }
- (void)setSecureTextEntry:(BOOL)v { _secure = v; [self setNeedsDisplay:YES]; }
- (UITextContentType)textContentType { return _contentType; }
- (void)setTextContentType:(UITextContentType)t { _contentType = [t copy]; }
- (NSInteger)macbox_caret { return _caret; }
- (void)setMacbox_caret:(NSInteger)c { _caret = MAX(0, MIN(c, (NSInteger)[_text length])); [self setNeedsDisplay:YES]; }
- (BOOL)hasText { return [_text length] > 0; }

// --- geometry ---------------------------------------------------------------------------------
- (BOOL)macbox_show:(UITextFieldViewMode)m
{
	return m == UITextFieldViewModeAlways || (m == UITextFieldViewModeWhileEditing && _editing) || (m == UITextFieldViewModeUnlessEditing && !_editing);
}
- (CGRect)borderRectForBounds:(CGRect)b { return b; }
- (CGRect)clearButtonRectForBounds:(CGRect)b { return CGRectMake(CGRectGetMaxX(b) - 26 - ([self macbox_show:_rightMode] && _rightView ? [_rightView frame].size.width : 0), CGRectGetMidY(b) - 9, 18, 18); }
- (CGRect)textRectForBounds:(CGRect)b
{
	CGFloat inset = _border == UITextBorderStyleNone ? 0 : 7;
	CGRect r = CGRectInset(b, inset, 0);
	if (_leftView && [self macbox_show:_leftMode]) { CGFloat w = [_leftView frame].size.width; r.origin.x = b.origin.x + w + 4; r.size.width -= w + 4 - inset; }
	if (_rightView && [self macbox_show:_rightMode]) r.size.width -= [_rightView frame].size.width;
	if ([self macbox_show:_clearMode] && [_text length]) r.size.width -= 26;
	return r;
}
- (CGRect)editingRectForBounds:(CGRect)b { return [self textRectForBounds:b]; }
- (CGRect)placeholderRectForBounds:(CGRect)b { return [self textRectForBounds:b]; }
- (CGSize)intrinsicContentSize
{
	CGFloat lh = MBLineHeight(_font);
	NSString *s = [_text length] ? [self macbox_display] : ([self placeholder] ?: @"");
	CGFloat w = MBTextSize(s, _font).width + (_border == UITextBorderStyleNone ? 0 : 14);
	CGFloat h = _border == UITextBorderStyleNone ? lh : (_border == UITextBorderStyleRoundedRect ? fmax(34, lh + 13) : lh + 10);
	return CGSizeMake(ceil(w), ceil(h));
}
- (CGSize)sizeThatFits:(CGSize)size { return [self intrinsicContentSize]; }
- (void)layoutSubviews
{
	NSRect b = [self bounds];
	if (_leftView) {
		if ([self macbox_show:_leftMode]) { if ([_leftView superview] != self) [self addSubview:_leftView]; NSRect f = [_leftView frame]; f.origin = NSMakePoint(_border == UITextBorderStyleNone ? 0 : 4, floor((b.size.height - f.size.height) / 2)); [_leftView setFrame:f]; }
		else [_leftView removeFromSuperview];
	}
	if (_rightView) {
		if ([self macbox_show:_rightMode]) { if ([_rightView superview] != self) [self addSubview:_rightView]; NSRect f = [_rightView frame]; f.origin = NSMakePoint(b.size.width - f.size.width - (_border == UITextBorderStyleNone ? 0 : 4), floor((b.size.height - f.size.height) / 2)); [_rightView setFrame:f]; }
		else [_rightView removeFromSuperview];
	}
}

- (NSString *)macbox_display
{
	if (!_secure) return _text;
	NSMutableString *s = [NSMutableString string];
	for (NSUInteger i = 0; i < [_text length]; i++) [s appendString:@"•"];
	return s;
}

// --- drawing ----------------------------------------------------------------------------------
- (void)drawRect:(NSRect)dirty
{
	CGContextRef c = UIGraphicsGetCurrentContext();
	NSRect b = [self bounds];
	UIColor *bg = [self backgroundColor];
	if (_border == UITextBorderStyleRoundedRect) {
		MBFillRoundedRect(c, CGRectInset(b, 0.5, 0.5), 5, bg ?: [UIColor whiteColor]);
		MBSetStroke(c, [UIColor colorWithWhite:0.78 alpha:1]);
		CGContextSetLineWidth(c, 1);
		CGContextBeginPath(c); MBAddRoundedRect(c, CGRectInset(b, 0.5, 0.5), 5); CGContextStrokePath(c);
	} else {
		if (bg) { MBSetFill(c, bg); CGContextFillRect(c, b); }
		if (_border == UITextBorderStyleLine || _border == UITextBorderStyleBezel) {
			MBSetStroke(c, _border == UITextBorderStyleLine ? [UIColor blackColor] : [UIColor colorWithWhite:0.6 alpha:1]);
			CGContextSetLineWidth(c, 1);
			CGContextStrokeRect(c, CGRectInset(b, 0.5, 0.5));
		}
	}
	CGRect tr = [self textRectForBounds:b];
	CGFloat lh = MBLineHeight(_font), y = floor(CGRectGetMidY(tr) - lh / 2);
	CGContextSaveGState(c);
	CGContextClipToRect(c, tr);
	if ([_text length] == 0) {
		NSString *ph = [self placeholder];
		if ([ph length]) {
			CGFloat w = MBTextSize(ph, _font).width, x = tr.origin.x;
			if (_alignment == NSTextAlignmentCenter) x += floor((tr.size.width - w) / 2); else if (_alignment == NSTextAlignmentRight) x += tr.size.width - w;
			MBDrawText(ph, _font, [UIColor placeholderTextColor], CGPointMake(x, y));
		}
		if (_editing) {
			CGFloat x = tr.origin.x;
			if (_alignment == NSTextAlignmentCenter) x += floor(tr.size.width / 2); else if (_alignment == NSTextAlignmentRight) x += tr.size.width - 2;
			MBSetFill(c, MBTintColor(self)); CGContextFillRect(c, CGRectMake(x, y + 1, 2, lh - 2));
		}
	} else {
		NSString *disp = [self macbox_display];
		CGFloat w = MBTextSize(disp, _font).width;
		CGFloat caretX = MBTextSize([disp substringToIndex:MIN((NSUInteger)_caret, [disp length])], _font).width;
		CGFloat x = tr.origin.x;
		if (w <= tr.size.width - 2) {
			_scrollX = 0;
			if (_alignment == NSTextAlignmentCenter) x += floor((tr.size.width - w) / 2); else if (_alignment == NSTextAlignmentRight) x += tr.size.width - w - 2;
		} else { // scroll horizontally so the caret stays visible
			if (caretX - _scrollX > tr.size.width - 2) _scrollX = caretX - tr.size.width + 2;
			if (caretX - _scrollX < 0) _scrollX = caretX;
			if (!_editing) _scrollX = 0;
			x -= _scrollX;
		}
		MBDrawText(disp, _font, [self isEnabled] ? _textColor : [UIColor colorWithWhite:0.6 alpha:1], CGPointMake(x, y));
		if (_editing) { MBSetFill(c, MBTintColor(self)); CGContextFillRect(c, CGRectMake(x + caretX, y + 1, 2, lh - 2)); }
	}
	CGContextRestoreGState(c);
	if ([self macbox_show:_clearMode] && [_text length]) {
		CGRect cr = [self clearButtonRectForBounds:b];
		MBSetFill(c, [UIColor colorWithWhite:0.75 alpha:1]);
		CGContextFillEllipseInRect(c, cr);
		MBSetStroke(c, [UIColor whiteColor]);
		CGContextSetLineWidth(c, 1.6);
		CGContextBeginPath(c);
		CGContextMoveToPoint(c, cr.origin.x + 6, cr.origin.y + 6); CGContextAddLineToPoint(c, CGRectGetMaxX(cr) - 6, CGRectGetMaxY(cr) - 6);
		CGContextMoveToPoint(c, CGRectGetMaxX(cr) - 6, cr.origin.y + 6); CGContextAddLineToPoint(c, cr.origin.x + 6, CGRectGetMaxY(cr) - 6);
		CGContextStrokePath(c);
	}
}

// --- focus ------------------------------------------------------------------------------------
- (BOOL)canBecomeFirstResponder { return [self isEnabled]; }
- (BOOL)acceptsFirstResponder { return _requesting || _editing; }
- (BOOL)isFirstResponder { return [self window] != nil && [[self window] firstResponder] == self; }

- (void)macbox_beginEditing
{
	_editing = YES;
	if (_clearsOnBegin) [_text setString:@""];
	_caret = [_text length];
	if (MBTraceText()) fprintf(stderr, "[uikit-text] begin editing %p \"%s\"\n", self, [[self placeholder] ?: @"" UTF8String]);
	[self sendActionsForControlEvents:UIControlEventEditingDidBegin];
	id d = _delegate;
	if ([d respondsToSelector:@selector(textFieldDidBeginEditing:)]) [d textFieldDidBeginEditing:self];
	[[NSNotificationCenter defaultCenter] postNotificationName:UITextFieldTextDidBeginEditingNotification object:self];
	MBKeyboardShow(self);
	[self setNeedsLayout];
	[self setNeedsDisplay:YES];
}
- (void)macbox_endEditing
{
	_editing = NO;
	if (MBTraceText()) fprintf(stderr, "[uikit-text] end editing %p \"%s\"\n", self, [_text UTF8String]);
	[self sendActionsForControlEvents:UIControlEventEditingDidEnd];
	id d = _delegate;
	if ([d respondsToSelector:@selector(textFieldDidEndEditing:reason:)]) [d textFieldDidEndEditing:self reason:UITextFieldDidEndEditingReasonCommitted];
	else if ([d respondsToSelector:@selector(textFieldDidEndEditing:)]) [d textFieldDidEndEditing:self];
	[[NSNotificationCenter defaultCenter] postNotificationName:UITextFieldTextDidEndEditingNotification object:self];
	MBKeyboardHide(self);
	[self setNeedsLayout];
	[self setNeedsDisplay:YES];
}

- (BOOL)becomeFirstResponder
{
	if (MBMakingFirstResponder > 0) { // AppKit: -[NSWindow makeFirstResponder:self] is asking
		if (_editing) return YES;
		if (![self isEnabled]) return NO;
		id d = _delegate;
		if ([d respondsToSelector:@selector(textFieldShouldBeginEditing:)] && ![d textFieldShouldBeginEditing:self]) return NO;
		[self macbox_beginEditing];
		return YES;
	}
	if ([self isFirstResponder]) return YES;
	NSWindow *w = [self window];
	if (w == nil) return NO;
	_requesting = YES;
	BOOL ok = [w makeFirstResponder:self];
	_requesting = NO;
	MacboxUIKitScheduleUpdate();
	return ok && [w firstResponder] == self;
}
- (BOOL)resignFirstResponder
{
	if (MBMakingFirstResponder > 0) {
		if (!_editing) return YES;
		id d = _delegate;
		if ([d respondsToSelector:@selector(textFieldShouldEndEditing:)] && ![d textFieldShouldEndEditing:self]) return NO;
		[self macbox_endEditing];
		return YES;
	}
	if (![self isFirstResponder]) { if (_editing) [self macbox_endEditing]; return YES; }
	NSWindow *w = [self window];
	[w makeFirstResponder:nil];
	MacboxUIKitScheduleUpdate();
	return [w firstResponder] != self;
}
- (void)viewWillMoveToWindow:(NSWindow *)w
{
	if (w == nil && _editing) { [[self window] makeFirstResponder:nil]; if (_editing) [self macbox_endEditing]; }
	[super viewWillMoveToWindow:w];
}

// --- touches ----------------------------------------------------------------------------------
- (void)touchesEnded:(NSSet *)touches withEvent:(UIEvent *)event
{
	BOOL wasTracking = [self isTracking];
	[super touchesEnded:touches withEvent:event]; // UIControl: TouchUpInside / Outside
	if (!wasTracking || ![self isEnabled]) return;
	CGPoint p = [[touches anyObject] locationInView:self];
	if (!NSPointInRect(p, [self bounds])) return;
	if (_editing && [self macbox_show:_clearMode] && [_text length] && CGRectContainsPoint(CGRectInset([self clearButtonRectForBounds:[self bounds]], -6, -6), p)) {
		id d = _delegate;
		if ([d respondsToSelector:@selector(textFieldShouldClear:)] && ![d textFieldShouldClear:self]) return;
		[self macbox_replace:NSMakeRange(0, [_text length]) with:@"" ask:NO];
		return;
	}
	if (!_editing) { [self becomeFirstResponder]; return; }
	// place the caret at the tapped character boundary
	CGRect tr = [self textRectForBounds:[self bounds]];
	NSString *disp = [self macbox_display];
	CGFloat x = p.x - tr.origin.x + _scrollX;
	NSInteger best = [disp length];
	for (NSUInteger i = 0; i <= [disp length]; i++) {
		CGFloat w = MBTextSize([disp substringToIndex:i], _font).width;
		if (w >= x) { best = (i > 0 && w - x > x - MBTextSize([disp substringToIndex:i - 1], _font).width) ? i - 1 : i; break; }
	}
	[self setMacbox_caret:best];
}

// --- editing ----------------------------------------------------------------------------------
- (BOOL)macbox_replace:(NSRange)r with:(NSString *)s ask:(BOOL)ask
{
	id d = _delegate;
	if (ask && [d respondsToSelector:@selector(textField:shouldChangeCharactersInRange:replacementString:)] &&
	    ![d textField:self shouldChangeCharactersInRange:r replacementString:s]) {
		if (MBTraceText()) fprintf(stderr, "[uikit-text] delegate refused change \"%s\"\n", [s UTF8String]);
		return NO;
	}
	[_text replaceCharactersInRange:r withString:s];
	_caret = r.location + [s length];
	if (MBTraceText()) fprintf(stderr, "[uikit-text] text \"%s\" caret %ld\n", [_text UTF8String], (long)_caret);
	[self sendActionsForControlEvents:UIControlEventEditingChanged];
	[[NSNotificationCenter defaultCenter] postNotificationName:UITextFieldTextDidChangeNotification object:self];
	if ([d respondsToSelector:@selector(textFieldDidChangeSelection:)]) [d textFieldDidChangeSelection:self];
	[self invalidateIntrinsicContentSize];
	[self setNeedsDisplay:YES];
	return YES;
}
- (void)insertText:(NSString *)t { if ([t length]) [self macbox_replace:NSMakeRange(_caret, 0) with:t ask:YES]; }
- (void)deleteBackward
{
	if (_caret <= 0) return;
	NSRange r = [_text rangeOfComposedCharacterSequenceAtIndex:_caret - 1];
	[self macbox_replace:r with:@"" ask:YES];
}
- (void)keyDown:(NSEvent *)e
{
	if (!_editing) { [super keyDown:e]; return; }
	NSString *text = nil;
	MBKey k = MBClassify(e, &text);
	switch (k) {
	case MBKeyText: [self insertText:text]; break;
	case MBKeyBackspace: [self deleteBackward]; break;
	case MBKeyDelete:
		if (_caret < (NSInteger)[_text length]) [self macbox_replace:[_text rangeOfComposedCharacterSequenceAtIndex:_caret] with:@"" ask:YES];
		break;
	case MBKeyLeft: [self setMacbox_caret:_caret - 1]; break;
	case MBKeyRight: [self setMacbox_caret:_caret + 1]; break;
	case MBKeyHome: case MBKeyUp: [self setMacbox_caret:0]; break;
	case MBKeyEnd: case MBKeyDown: [self setMacbox_caret:[_text length]]; break;
	case MBKeyReturn: {
		if (MBTraceText()) fprintf(stderr, "[uikit-text] return \"%s\"\n", [_text UTF8String]);
		id d = _delegate;
		if ([d respondsToSelector:@selector(textFieldShouldReturn:)]) [d textFieldShouldReturn:self];
		BOOL exitTarget = ([self allControlEvents] & UIControlEventEditingDidEndOnExit) != 0;
		[self sendActionsForControlEvents:UIControlEventEditingDidEndOnExit];
		if (exitTarget && _editing) [self resignFirstResponder];
		break;
	}
	case MBKeyTab: MBFocusNext(self, NO); break;
	case MBKeyBackTab: MBFocusNext(self, YES); break;
	default: break;
	}
	MacboxUIKitUpdateNow(self);
}
@end

// =============================================================================================
// UITextView: a multi-line editor on UIScrollView. Lines are wrapped at word boundaries to the
// text container width; the caret is an insertion point; contentSize follows the text.
@implementation UITextView {
	NSMutableString *_text;
	UIFont *_font;
	UIColor *_textColor;
	NSTextAlignment _alignment;
	BOOL _notEditable, _notSelectable, _editing, _requesting, _secure;
	UIEdgeInsets _inset;
	NSInteger _caret;
	UITextAutocapitalizationType _autocap;
	UITextAutocorrectionType _autocorrect;
	UIKeyboardType _kbType;
	UIReturnKeyType _returnType;
}
- (instancetype)initWithFrame:(CGRect)frame
{
	self = [super initWithFrame:frame];
	if (self) {
		_text = [NSMutableString string];
		_font = [UIFont systemFontOfSize:12];
		_textColor = [UIColor blackColor];
		_inset = UIEdgeInsetsMake(8, 5, 8, 5);
		[self setBackgroundColor:[UIColor whiteColor]];
	}
	return self;
}
- (id<UITextViewDelegate>)delegate { return (id<UITextViewDelegate>)[super delegate]; }
- (void)setDelegate:(id<UITextViewDelegate>)d { [super setDelegate:d]; }
- (NSString *)text { return [_text copy]; }
- (void)setText:(NSString *)t { [_text setString:t ?: @""]; _caret = [_text length]; [self macbox_relayout]; }
- (NSAttributedString *)attributedText { return [[NSAttributedString alloc] initWithString:[self text]]; }
- (void)setAttributedText:(NSAttributedString *)a { [self setText:[a string]]; }
- (UIFont *)font { return _font; }
- (void)setFont:(UIFont *)f { _font = f ?: [UIFont systemFontOfSize:12]; [self macbox_relayout]; }
- (UIColor *)textColor { return _textColor; }
- (void)setTextColor:(UIColor *)c { _textColor = c ?: [UIColor blackColor]; [self setNeedsDisplay:YES]; }
- (NSTextAlignment)textAlignment { return _alignment; }
- (void)setTextAlignment:(NSTextAlignment)a { _alignment = a; [self setNeedsDisplay:YES]; }
- (BOOL)isEditable { return !_notEditable; }
- (void)setEditable:(BOOL)e { _notEditable = !e; if (!e && _editing) [self resignFirstResponder]; }
- (BOOL)isSelectable { return !_notSelectable; }
- (void)setSelectable:(BOOL)s { _notSelectable = !s; }
- (UIEdgeInsets)textContainerInset { return _inset; }
- (void)setTextContainerInset:(UIEdgeInsets)i { _inset = i; [self macbox_relayout]; }
- (NSRange)selectedRange { return NSMakeRange(_caret, 0); }
- (void)setSelectedRange:(NSRange)r { _caret = MIN(r.location, [_text length]); [self setNeedsDisplay:YES]; }
- (UITextAutocapitalizationType)autocapitalizationType { return _autocap; }
- (void)setAutocapitalizationType:(UITextAutocapitalizationType)t { _autocap = t; }
- (UITextAutocorrectionType)autocorrectionType { return _autocorrect; }
- (void)setAutocorrectionType:(UITextAutocorrectionType)t { _autocorrect = t; }
- (UIKeyboardType)keyboardType { return _kbType; }
- (void)setKeyboardType:(UIKeyboardType)t { _kbType = t; }
- (UIReturnKeyType)returnKeyType { return _returnType; }
- (void)setReturnKeyType:(UIReturnKeyType)t { _returnType = t; }
- (BOOL)isSecureTextEntry { return _secure; }
- (void)setSecureTextEntry:(BOOL)s { _secure = s; }
- (BOOL)hasText { return [_text length] > 0; }

// Lines as ranges of _text, wrapped greedily at spaces to width.
- (NSArray *)macbox_lines
{
	CGFloat width = [self bounds].size.width - _inset.left - _inset.right;
	NSMutableArray *lines = [NSMutableArray array];
	NSUInteger len = [_text length], start = 0;
	while (start <= len) {
		NSRange nl = [_text rangeOfString:@"\n" options:0 range:NSMakeRange(start, len - start)];
		NSUInteger paraEnd = nl.location == NSNotFound ? len : nl.location;
		NSUInteger ls = start;
		while (YES) {
			NSUInteger le = paraEnd;
			if (width > 0 && MBTextSize([_text substringWithRange:NSMakeRange(ls, le - ls)], _font).width > width) {
				NSUInteger lastSpace = NSNotFound, fit = ls;
				for (NSUInteger i = ls + 1; i <= paraEnd; i++) {
					if (MBTextSize([_text substringWithRange:NSMakeRange(ls, i - ls)], _font).width > width) break;
					fit = i;
					if (i < paraEnd && [_text characterAtIndex:i] == ' ') lastSpace = i;
				}
				le = lastSpace != NSNotFound && lastSpace > ls ? lastSpace + 1 : MAX(fit, ls + 1);
			}
			[lines addObject:[NSValue valueWithRange:NSMakeRange(ls, le - ls)]];
			if (le >= paraEnd) break;
			ls = le;
		}
		if (nl.location == NSNotFound) break;
		start = nl.location + 1;
	}
	return lines;
}
- (void)macbox_relayout
{
	CGFloat h = [[self macbox_lines] count] * MBLineHeight(_font) + _inset.top + _inset.bottom;
	[self setContentSize:CGSizeMake([self bounds].size.width, h)];
	[self invalidateIntrinsicContentSize];
	[self setNeedsDisplay:YES];
}
- (void)setFrameSize:(NSSize)s { [super setFrameSize:s]; [self macbox_relayout]; }
- (CGSize)intrinsicContentSize
{
	if ([self isScrollEnabled]) return CGSizeMake(UIViewNoIntrinsicMetric, UIViewNoIntrinsicMetric);
	return CGSizeMake(UIViewNoIntrinsicMetric, [[self macbox_lines] count] * MBLineHeight(_font) + _inset.top + _inset.bottom);
}
- (void)drawRect:(NSRect)dirty
{
	CGContextRef c = UIGraphicsGetCurrentContext();
	UIColor *bg = [self backgroundColor];
	if (bg) { MBSetFill(c, bg); CGContextFillRect(c, dirty); }
	CGFloat lh = MBLineHeight(_font), y = _inset.top, width = [self bounds].size.width - _inset.left - _inset.right;
	NSArray *lines = [self macbox_lines];
	for (NSValue *v in lines) {
		NSRange r = [v rangeValue];
		NSString *s = [[_text substringWithRange:r] stringByTrimmingCharactersInSet:[NSCharacterSet newlineCharacterSet]];
		CGFloat w = MBTextSize(s, _font).width, x = _inset.left;
		if (_alignment == NSTextAlignmentCenter) x += floor((width - w) / 2); else if (_alignment == NSTextAlignmentRight) x += width - w;
		MBDrawText(s, _font, _textColor, CGPointMake(x, y));
		if (_editing && (NSUInteger)_caret >= r.location && ((NSUInteger)_caret < NSMaxRange(r) || (v == [lines lastObject] && (NSUInteger)_caret == NSMaxRange(r)) ||
		                 ((NSUInteger)_caret == NSMaxRange(r) && NSMaxRange(r) > 0 && [_text characterAtIndex:NSMaxRange(r) - 1] != ' ' && [_text characterAtIndex:MIN(NSMaxRange(r), [_text length] - 1)] == '\n'))) {
			NSUInteger upto = MIN((NSUInteger)_caret - r.location, [s length]);
			CGFloat cx = x + MBTextSize([s substringToIndex:upto], _font).width;
			MBSetFill(c, MBTintColor(self)); CGContextFillRect(c, CGRectMake(cx, y + 1, 2, lh - 2));
		}
		y += lh;
	}
	if (_editing && [lines count] == 0) { MBSetFill(c, MBTintColor(self)); CGContextFillRect(c, CGRectMake(_inset.left, _inset.top + 1, 2, lh - 2)); }
}

- (BOOL)canBecomeFirstResponder { return !_notEditable; }
- (BOOL)acceptsFirstResponder { return _requesting || _editing; }
- (BOOL)isFirstResponder { return [self window] != nil && [[self window] firstResponder] == self; }
- (void)macbox_begin
{
	_editing = YES;
	_caret = [_text length];
	id d = [self delegate];
	if ([d respondsToSelector:@selector(textViewDidBeginEditing:)]) [d textViewDidBeginEditing:self];
	[[NSNotificationCenter defaultCenter] postNotificationName:UITextViewTextDidBeginEditingNotification object:self];
	MBKeyboardShow(self);
	[self setNeedsDisplay:YES];
}
- (void)macbox_end
{
	_editing = NO;
	id d = [self delegate];
	if ([d respondsToSelector:@selector(textViewDidEndEditing:)]) [d textViewDidEndEditing:self];
	[[NSNotificationCenter defaultCenter] postNotificationName:UITextViewTextDidEndEditingNotification object:self];
	MBKeyboardHide(self);
	[self setNeedsDisplay:YES];
}
- (BOOL)becomeFirstResponder
{
	if (MBMakingFirstResponder > 0) {
		if (_editing) return YES;
		if (_notEditable) return NO;
		id d = [self delegate];
		if ([d respondsToSelector:@selector(textViewShouldBeginEditing:)] && ![d textViewShouldBeginEditing:self]) return NO;
		[self macbox_begin];
		return YES;
	}
	if ([self isFirstResponder]) return YES;
	NSWindow *w = [self window];
	if (w == nil) return NO;
	_requesting = YES;
	BOOL ok = [w makeFirstResponder:self];
	_requesting = NO;
	MacboxUIKitScheduleUpdate();
	return ok && [w firstResponder] == self;
}
- (BOOL)resignFirstResponder
{
	if (MBMakingFirstResponder > 0) {
		if (!_editing) return YES;
		id d = [self delegate];
		if ([d respondsToSelector:@selector(textViewShouldEndEditing:)] && ![d textViewShouldEndEditing:self]) return NO;
		[self macbox_end];
		return YES;
	}
	if (![self isFirstResponder]) { if (_editing) [self macbox_end]; return YES; }
	NSWindow *w = [self window];
	[w makeFirstResponder:nil];
	MacboxUIKitScheduleUpdate();
	return [w firstResponder] != self;
}
- (void)touchesEnded:(NSSet *)touches withEvent:(UIEvent *)event
{
	BOOL drag = [self isDragging];
	[super touchesEnded:touches withEvent:event];
	if (!drag && !_notEditable && !_editing) [self becomeFirstResponder];
}
- (BOOL)macbox_replace:(NSRange)r with:(NSString *)s
{
	id d = [self delegate];
	if ([d respondsToSelector:@selector(textView:shouldChangeTextInRange:replacementText:)] && ![d textView:self shouldChangeTextInRange:r replacementText:s]) return NO;
	[_text replaceCharactersInRange:r withString:s];
	_caret = r.location + [s length];
	[self macbox_relayout];
	if ([d respondsToSelector:@selector(textViewDidChange:)]) [d textViewDidChange:self];
	[[NSNotificationCenter defaultCenter] postNotificationName:UITextViewTextDidChangeNotification object:self];
	// keep the caret line visible
	CGFloat lh = MBLineHeight(_font), caretY = _inset.top;
	for (NSValue *v in [self macbox_lines]) { NSRange lr = [v rangeValue]; if ((NSUInteger)_caret <= NSMaxRange(lr)) break; caretY += lh; }
	[self scrollRectToVisible:CGRectMake(0, caretY, 1, lh + _inset.bottom) animated:NO];
	return YES;
}
- (void)insertText:(NSString *)t { if ([t length]) [self macbox_replace:NSMakeRange(_caret, 0) with:t]; }
- (void)deleteBackward { if (_caret > 0) [self macbox_replace:[_text rangeOfComposedCharacterSequenceAtIndex:_caret - 1] with:@""]; }
- (void)keyDown:(NSEvent *)e
{
	if (!_editing) { [super keyDown:e]; return; }
	NSString *text = nil;
	switch (MBClassify(e, &text)) {
	case MBKeyText: [self insertText:text]; break;
	case MBKeyReturn: [self insertText:@"\n"]; break;
	case MBKeyBackspace: [self deleteBackward]; break;
	case MBKeyDelete: if (_caret < (NSInteger)[_text length]) [self macbox_replace:[_text rangeOfComposedCharacterSequenceAtIndex:_caret] with:@""]; break;
	case MBKeyLeft: if (_caret > 0) _caret--; break;
	case MBKeyRight: if (_caret < (NSInteger)[_text length]) _caret++; break;
	case MBKeyHome: case MBKeyUp: _caret = 0; break;
	case MBKeyEnd: case MBKeyDown: _caret = [_text length]; break;
	case MBKeyTab: MBFocusNext(self, NO); break;
	case MBKeyBackTab: MBFocusNext(self, YES); break;
	default: break;
	}
	[self setNeedsDisplay:YES];
	MacboxUIKitUpdateNow(self);
}
@end
