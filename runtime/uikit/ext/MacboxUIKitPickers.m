// MacboxUIKitPickers.m - compiled INTO UIKit.framework by runtime/uikit/build-uikit.sh.
//
// UIRefreshControl, UISearchBar, UISearchTextField, UISearchController, UIPickerView and
// UIDatePicker (see ext/include/UIKit/UIPickerView.h). Clean-room, from Apple's public UIKit
// documentation. MACBOX_UIKIT_TRACE=picker prints selections.
#import "MacboxUIKitInternal.h"
#import <UIKit/UIPickerView.h>
#import <UIKit/UISwitch.h>
#import <UIKit/UITouch.h>
#import "UIKitPrivate.h"

UIImage *MBGlyphImage(NSString *name, CGFloat points); // MacboxUIKitSymbols.m
static BOOL MBPT(void) { return MacboxUIKitTrace("picker"); }

// =============================================================================================
@implementation UIRefreshControl {
	BOOL _refreshing;
	NSAttributedString *_title;
	CGFloat _pull;
	__weak UIScrollView *_sv;
}
- (instancetype)init { return [self initWithFrame:CGRectMake(0, -60, 320, 60)]; }
- (instancetype)initWithFrame:(CGRect)f
{
	self = [super initWithFrame:f];
	if (self) [self setUserInteractionEnabled:NO];
	return self;
}
- (BOOL)isRefreshing { return _refreshing; }
- (NSAttributedString *)attributedTitle { return _title; }
- (void)setAttributedTitle:(NSAttributedString *)t { _title = [t copy]; [self setNeedsDisplay:YES]; }
- (void)macbox_attachTo:(UIScrollView *)sv
{
	_sv = sv;
	[self setFrame:CGRectMake(0, -60, [sv bounds].size.width, 60)];
	[self setAutoresizingMask:NSViewWidthSizable];
	[sv addSubview:self];
}
- (void)macbox_pullFraction:(CGFloat)f { CGFloat p = fmin(fmax(f, 0), 1); if (p != _pull) { _pull = p; [self setNeedsDisplay:YES]; } }
- (void)macbox_userTriggered
{
	if (_refreshing) return;
	[self beginRefreshing];
	if (MBPT()) fprintf(stderr, "[uikit-picker] refresh control: value changed\n");
	[self sendActionsForControlEvents:UIControlEventValueChanged];
}
- (void)beginRefreshing
{
	if (_refreshing) return;
	_refreshing = YES;
	[self setNeedsDisplay:YES];
	[self macbox_setInset:60];
}
- (void)endRefreshing
{
	if (!_refreshing) return;
	_refreshing = NO;
	[self setNeedsDisplay:YES];
	[self macbox_setInset:0];
}
- (void)macbox_setInset:(CGFloat)inset
{
	UIScrollView *sv = _sv;
	if (sv == nil) return;
	NSMethodSignature *sig = [sv methodSignatureForSelector:@selector(macbox_setRefreshInset:animated:)];
	if (sig == nil) return;
	NSInvocation *inv = [NSInvocation invocationWithMethodSignature:sig];
	[inv setSelector:@selector(macbox_setRefreshInset:animated:)];
	BOOL animated = YES;
	[inv setArgument:&inset atIndex:2];
	[inv setArgument:&animated atIndex:3];
	[inv invokeWithTarget:sv];
}
- (void)drawRect:(NSRect)r
{
	CGContextRef c = UIGraphicsGetCurrentContext();
	NSRect b = [self bounds];
	CGFloat p = _refreshing ? 1 : _pull;
	if (p <= 0.02) return;
	CGFloat cx = NSMidX(b), cy = _title ? 22 : NSMidY(b), rad = 10;
	UIColor *base = [UIColor grayColor];
	CGContextSetLineWidth(c, 2.2);
	CGContextSetLineCap(c, kCGLineCapRound);
	int spokes = (int)ceil(p * 8);
	for (int i = 0; i < spokes; i++) {
		double a = -M_PI / 2 + i * M_PI / 4;
		MBSetStroke(c, [base colorWithAlphaComponent:_refreshing ? 0.25 + 0.75 * i / 7.0 : 0.8]);
		CGContextBeginPath(c);
		CGContextMoveToPoint(c, cx + cos(a) * rad * 0.45, cy + sin(a) * rad * 0.45);
		CGContextAddLineToPoint(c, cx + cos(a) * rad, cy + sin(a) * rad);
		CGContextStrokePath(c);
	}
	if (_title) {
		UIFont *f = [UIFont systemFontOfSize:13];
		NSString *t = [_title string];
		CGSize s = MBTextSize(t, f);
		MBDrawText(t, f, [UIColor grayColor], CGPointMake(floor(cx - s.width / 2), 38));
	}
}
@end

// =============================================================================================
@implementation UISearchTextField
@end

@interface MBSearchFieldGlue : NSObject <UITextFieldDelegate>
@property (nonatomic, weak) UISearchBar *bar;
@end

@interface UISearchBar ()
- (void)macbox_changed;
- (void)macbox_cancel:(id)sender;
@end

@implementation UISearchBar {
	UISearchTextField *_field;
	UIButton *_cancel;
	MBSearchFieldGlue *_glue;
	__weak id<UISearchBarDelegate> _delegate;
	NSString *_prompt;
	BOOL _showsCancel, _showsScope;
	UISearchBarStyle _style;
	UIColor *_barTint;
	NSArray *_scopes;
	NSInteger _scope;
}
- (instancetype)initWithFrame:(CGRect)frame
{
	if (frame.size.height < 1) frame.size.height = 56;
	if (frame.size.width < 1) frame.size.width = 320;
	self = [super initWithFrame:frame];
	if (self) {
		_field = [[UISearchTextField alloc] initWithFrame:CGRectMake(8, 10, frame.size.width - 16, 36)];
		[_field setBorderStyle:UITextBorderStyleNone];
		[_field setBackgroundColor:MBColor(118, 118, 128, 0.12)];
		_field.layer.cornerRadius = 10;
		[_field setFont:[UIFont systemFontOfSize:17]];
		[_field setPlaceholder:@"Search"];
		[_field setReturnKeyType:UIReturnKeySearch];
		[_field setClearButtonMode:UITextFieldViewModeWhileEditing];
		UIImageView *mag = [[UIImageView alloc] initWithImage:[MBGlyphImage(@"magnifyingglass", 16) imageWithRenderingMode:UIImageRenderingModeAlwaysTemplate]];
		[mag setFrame:CGRectMake(0, 0, 30, 20)];
		[mag setContentMode:UIViewContentModeCenter];
		[mag setTintColor:[UIColor systemGrayColor]];
		[_field setLeftView:mag];
		[_field setLeftViewMode:UITextFieldViewModeAlways];
		_glue = [MBSearchFieldGlue new];
		_glue.bar = self;
		[_field setDelegate:_glue];
		[_field addTarget:self action:@selector(macbox_changed) forControlEvents:UIControlEventEditingChanged];
		[self addSubview:_field];
		_cancel = [UIButton buttonWithType:UIButtonTypeSystem];
		[_cancel setTitle:@"Cancel" forState:UIControlStateNormal];
		[_cancel addTarget:self action:@selector(macbox_cancel:) forControlEvents:UIControlEventTouchUpInside];
		[_cancel setHidden:YES];
		[self addSubview:_cancel];
	}
	return self;
}
- (instancetype)init { return [self initWithFrame:CGRectZero]; }
- (CGSize)intrinsicContentSize { return CGSizeMake(UIViewNoIntrinsicMetric, 56); }
- (CGSize)sizeThatFits:(CGSize)size { return CGSizeMake(size.width < 1e5 ? size.width : [self bounds].size.width, 56); }
- (void)layoutSubviews
{
	NSRect b = [self bounds];
	CGFloat cw = _showsCancel ? MBTextSize(@"Cancel", [UIFont systemFontOfSize:17]).width + 16 : 0;
	[_field setFrame:NSMakeRect(8, floor((b.size.height - 36) / 2), b.size.width - 16 - cw, 36)];
	[_cancel setHidden:!_showsCancel];
	[_cancel setFrame:NSMakeRect(b.size.width - cw - 4, floor((b.size.height - 36) / 2), cw, 36)];
}
- (void)drawRect:(NSRect)r
{
	CGContextRef c = UIGraphicsGetCurrentContext();
	MBSetFill(c, _barTint ?: ([self backgroundColor] ?: [UIColor systemBackgroundColor]));
	CGContextFillRect(c, [self bounds]);
}
- (id<UISearchBarDelegate>)delegate { return _delegate; }
- (void)setDelegate:(id<UISearchBarDelegate>)d { _delegate = d; }
- (NSString *)text { return [_field text] ?: @""; }
- (void)setText:(NSString *)t { [_field setText:t]; }
- (NSString *)placeholder { return [_field placeholder]; }
- (void)setPlaceholder:(NSString *)p { [_field setPlaceholder:p]; }
- (NSString *)prompt { return _prompt; }
- (void)setPrompt:(NSString *)p { _prompt = [p copy]; }
- (BOOL)showsCancelButton { return _showsCancel; }
- (void)setShowsCancelButton:(BOOL)v { _showsCancel = v; [self setNeedsLayout]; }
- (void)setShowsCancelButton:(BOOL)v animated:(BOOL)a { [self setShowsCancelButton:v]; }
- (UISearchBarStyle)searchBarStyle { return _style; }
- (void)setSearchBarStyle:(UISearchBarStyle)s { _style = s; }
- (UIColor *)barTintColor { return _barTint; }
- (void)setBarTintColor:(UIColor *)c { _barTint = c; [self setNeedsDisplay:YES]; }
- (UISearchTextField *)searchTextField { return _field; }
- (NSArray *)scopeButtonTitles { return _scopes; }
- (void)setScopeButtonTitles:(NSArray *)a { _scopes = [a copy]; }
- (NSInteger)selectedScopeButtonIndex { return _scope; }
- (void)setSelectedScopeButtonIndex:(NSInteger)i { _scope = i; }
- (BOOL)showsScopeBar { return _showsScope; }
- (void)setShowsScopeBar:(BOOL)v { _showsScope = v; }
- (UITextAutocapitalizationType)autocapitalizationType { return [_field autocapitalizationType]; }
- (void)setAutocapitalizationType:(UITextAutocapitalizationType)t { [_field setAutocapitalizationType:t]; }
- (UITextAutocorrectionType)autocorrectionType { return [_field autocorrectionType]; }
- (void)setAutocorrectionType:(UITextAutocorrectionType)t { [_field setAutocorrectionType:t]; }
- (UIKeyboardType)keyboardType { return [_field keyboardType]; }
- (void)setKeyboardType:(UIKeyboardType)t { [_field setKeyboardType:t]; }
- (BOOL)becomeFirstResponder { return [_field becomeFirstResponder]; }
- (BOOL)resignFirstResponder { return [_field resignFirstResponder]; }
- (BOOL)isFirstResponder { return [_field isFirstResponder]; }
- (void)macbox_changed
{
	id<UISearchBarDelegate> d = _delegate;
	if ([d respondsToSelector:@selector(searchBar:textDidChange:)]) [d searchBar:self textDidChange:[self text]];
	[[NSNotificationCenter defaultCenter] postNotificationName:@"MacboxSearchBarTextDidChange" object:self];
}
- (void)macbox_cancel:(id)sender
{
	id<UISearchBarDelegate> d = _delegate;
	if ([d respondsToSelector:@selector(searchBarCancelButtonClicked:)]) [d searchBarCancelButtonClicked:self];
	[[NSNotificationCenter defaultCenter] postNotificationName:@"MacboxSearchBarCancel" object:self];
}
@end

@implementation MBSearchFieldGlue
- (BOOL)textFieldShouldBeginEditing:(UITextField *)tf
{
	UISearchBar *b = self.bar; id<UISearchBarDelegate> d = [b delegate];
	return ![d respondsToSelector:@selector(searchBarShouldBeginEditing:)] || [d searchBarShouldBeginEditing:b];
}
- (void)textFieldDidBeginEditing:(UITextField *)tf
{
	UISearchBar *b = self.bar; id<UISearchBarDelegate> d = [b delegate];
	if ([d respondsToSelector:@selector(searchBarTextDidBeginEditing:)]) [d searchBarTextDidBeginEditing:b];
	[[NSNotificationCenter defaultCenter] postNotificationName:@"MacboxSearchBarBegin" object:b];
}
- (BOOL)textFieldShouldEndEditing:(UITextField *)tf
{
	UISearchBar *b = self.bar; id<UISearchBarDelegate> d = [b delegate];
	return ![d respondsToSelector:@selector(searchBarShouldEndEditing:)] || [d searchBarShouldEndEditing:b];
}
- (void)textFieldDidEndEditing:(UITextField *)tf
{
	UISearchBar *b = self.bar; id<UISearchBarDelegate> d = [b delegate];
	if ([d respondsToSelector:@selector(searchBarTextDidEndEditing:)]) [d searchBarTextDidEndEditing:b];
}
- (BOOL)textField:(UITextField *)tf shouldChangeCharactersInRange:(NSRange)r replacementString:(NSString *)s
{
	UISearchBar *b = self.bar; id<UISearchBarDelegate> d = [b delegate];
	return ![d respondsToSelector:@selector(searchBar:shouldChangeTextInRange:replacementText:)] || [d searchBar:b shouldChangeTextInRange:r replacementText:s];
}
- (BOOL)textFieldShouldReturn:(UITextField *)tf
{
	UISearchBar *b = self.bar; id<UISearchBarDelegate> d = [b delegate];
	if ([d respondsToSelector:@selector(searchBarSearchButtonClicked:)]) [d searchBarSearchButtonClicked:b];
	return YES;
}
- (BOOL)textFieldShouldClear:(UITextField *)tf { return YES; }
@end

// =============================================================================================
@implementation UISearchController {
	UISearchBar *_bar;
	__weak id<UISearchResultsUpdating> _updater;
	__weak id<UISearchControllerDelegate> _scDelegate;
	UIViewController *_results;
	BOOL _active, _obscures, _hidesNav, _autoCancel;
}
- (instancetype)initWithSearchResultsController:(UIViewController *)rc
{
	self = [super init];
	if (self) {
		_results = rc;
		_obscures = rc != nil; _hidesNav = YES; _autoCancel = YES;
		_bar = [[UISearchBar alloc] initWithFrame:CGRectMake(0, 0, 320, 56)];
		NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
		[nc addObserver:self selector:@selector(macbox_text:) name:@"MacboxSearchBarTextDidChange" object:_bar];
		[nc addObserver:self selector:@selector(macbox_begin:) name:@"MacboxSearchBarBegin" object:_bar];
		[nc addObserver:self selector:@selector(macbox_cancel:) name:@"MacboxSearchBarCancel" object:_bar];
	}
	return self;
}
- (instancetype)init { return [self initWithSearchResultsController:nil]; }
- (void)dealloc { [[NSNotificationCenter defaultCenter] removeObserver:self]; }
- (UISearchBar *)searchBar { return _bar; }
- (id<UISearchResultsUpdating>)searchResultsUpdater { return _updater; }
- (void)setSearchResultsUpdater:(id<UISearchResultsUpdating>)u { _updater = u; }
- (id<UISearchControllerDelegate>)delegate { return _scDelegate; }
- (void)setDelegate:(id<UISearchControllerDelegate>)d { _scDelegate = d; }
- (UIViewController *)searchResultsController { return _results; }
- (BOOL)obscuresBackgroundDuringPresentation { return _obscures; }
- (void)setObscuresBackgroundDuringPresentation:(BOOL)v { _obscures = v; }
- (BOOL)dimsBackgroundDuringPresentation { return _obscures; }
- (void)setDimsBackgroundDuringPresentation:(BOOL)v { _obscures = v; }
- (BOOL)hidesNavigationBarDuringPresentation { return _hidesNav; }
- (void)setHidesNavigationBarDuringPresentation:(BOOL)v { _hidesNav = v; }
- (BOOL)automaticallyShowsCancelButton { return _autoCancel; }
- (void)setAutomaticallyShowsCancelButton:(BOOL)v { _autoCancel = v; }
- (BOOL)isActive { return _active; }
- (void)setActive:(BOOL)a
{
	if (a == _active) return;
	id<UISearchControllerDelegate> d = _scDelegate;
	if (a && [d respondsToSelector:@selector(willPresentSearchController:)]) [d willPresentSearchController:self];
	if (!a && [d respondsToSelector:@selector(willDismissSearchController:)]) [d willDismissSearchController:self];
	_active = a;
	if (_autoCancel) [_bar setShowsCancelButton:a];
	if (!a) { [_bar setText:@""]; [_bar resignFirstResponder]; }
	[_updater updateSearchResultsForSearchController:self];
	if (a && [d respondsToSelector:@selector(didPresentSearchController:)]) [d didPresentSearchController:self];
	if (!a && [d respondsToSelector:@selector(didDismissSearchController:)]) [d didDismissSearchController:self];
}
- (void)macbox_begin:(NSNotification *)n { [self setActive:YES]; }
- (void)macbox_text:(NSNotification *)n { [_updater updateSearchResultsForSearchController:self]; }
- (void)macbox_cancel:(NSNotification *)n { [self setActive:NO]; }
@end

// =============================================================================================
// UIPickerView
@interface UIPickerView ()
- (void)macbox_select:(NSInteger)row component:(NSInteger)c animated:(BOOL)animated notify:(BOOL)notify;
@end

@implementation UIPickerView {
	__weak id<UIPickerViewDataSource> _dataSource;
	__weak id<UIPickerViewDelegate> _delegate;
	NSMutableArray *_selected;   // NSNumber per component
	NSMutableArray *_scroll;     // NSNumber: fractional row shown in the band, per component
	NSInteger _dragComponent;
	CGFloat _dragStartY, _dragStartScroll;
	BOOL _dragged, _showsIndicator;
}
- (instancetype)initWithFrame:(CGRect)frame
{
	if (frame.size.height < 1) frame.size.height = 216;
	if (frame.size.width < 1) frame.size.width = 320;
	self = [super initWithFrame:frame];
	if (self) { _selected = [NSMutableArray array]; _scroll = [NSMutableArray array]; _dragComponent = -1; }
	return self;
}
- (instancetype)init { return [self initWithFrame:CGRectZero]; }
- (CGSize)intrinsicContentSize { return CGSizeMake(UIViewNoIntrinsicMetric, 216); }
- (CGSize)sizeThatFits:(CGSize)size { return CGSizeMake(size.width < 1e5 ? size.width : 320, 216); }
- (id<UIPickerViewDataSource>)dataSource { return _dataSource; }
- (void)setDataSource:(id<UIPickerViewDataSource>)d { _dataSource = d; [self reloadAllComponents]; }
- (id<UIPickerViewDelegate>)delegate { return _delegate; }
- (void)setDelegate:(id<UIPickerViewDelegate>)d { _delegate = d; [self setNeedsDisplay:YES]; }
- (BOOL)showsSelectionIndicator { return _showsIndicator; }
- (void)setShowsSelectionIndicator:(BOOL)v { _showsIndicator = v; }
- (NSInteger)numberOfComponents { id ds = _dataSource; return ds ? [ds numberOfComponentsInPickerView:self] : 0; }
- (NSInteger)numberOfRowsInComponent:(NSInteger)c { id ds = _dataSource; return ds && c < [self numberOfComponents] ? [ds pickerView:self numberOfRowsInComponent:c] : 0; }
- (CGFloat)macbox_rowHeight:(NSInteger)c { id d = _delegate; return [d respondsToSelector:@selector(pickerView:rowHeightForComponent:)] ? [d pickerView:self rowHeightForComponent:c] : 32; }
- (CGRect)macbox_columnRect:(NSInteger)c
{
	NSInteger n = [self numberOfComponents];
	NSRect b = [self bounds];
	id d = _delegate;
	CGFloat inset = 8, gap = 4, total = b.size.width - 2 * inset - gap * (n - 1), x = inset, fixed = 0;
	NSInteger flexible = 0;
	CGFloat widths[32];
	for (NSInteger i = 0; i < n && i < 32; i++) {
		widths[i] = [d respondsToSelector:@selector(pickerView:widthForComponent:)] ? [d pickerView:self widthForComponent:i] : 0;
		if (widths[i] > 0) fixed += widths[i]; else flexible++;
	}
	for (NSInteger i = 0; i < n && i < 32; i++) {
		CGFloat w = widths[i] > 0 ? widths[i] : (flexible ? (total - fixed) / flexible : 0);
		if (i == c) return CGRectMake(floor(x), 0, floor(w), b.size.height);
		x += w + gap;
	}
	return CGRectZero;
}
- (CGSize)rowSizeForComponent:(NSInteger)c { return CGSizeMake([self macbox_columnRect:c].size.width, [self macbox_rowHeight:c]); }
- (void)macbox_sync
{
	NSInteger n = [self numberOfComponents];
	while ((NSInteger)[_selected count] < n) { [_selected addObject:@0]; [_scroll addObject:@0.0]; }
	while ((NSInteger)[_selected count] > n) { [_selected removeLastObject]; [_scroll removeLastObject]; }
	for (NSInteger c = 0; c < n; c++) {
		NSInteger rows = [self numberOfRowsInComponent:c], s = [_selected[c] integerValue];
		if (s >= rows) { _selected[c] = @(MAX(0, rows - 1)); _scroll[c] = @((double)MAX(0, rows - 1)); }
	}
}
- (void)reloadAllComponents { [self macbox_sync]; [self setNeedsDisplay:YES]; }
- (void)reloadComponent:(NSInteger)c { [self macbox_sync]; [self setNeedsDisplay:YES]; }
- (NSInteger)selectedRowInComponent:(NSInteger)c { [self macbox_sync]; return c < (NSInteger)[_selected count] ? [_selected[c] integerValue] : -1; }
- (void)selectRow:(NSInteger)row inComponent:(NSInteger)c animated:(BOOL)animated { [self macbox_select:row component:c animated:animated notify:NO]; }
- (void)macbox_select:(NSInteger)row component:(NSInteger)c animated:(BOOL)animated notify:(BOOL)notify
{
	[self macbox_sync];
	if (c < 0 || c >= (NSInteger)[_selected count]) return;
	NSInteger rows = [self numberOfRowsInComponent:c];
	if (rows == 0) return;
	row = MIN(MAX(row, 0), rows - 1);
	_selected[c] = @(row);
	double from = [_scroll[c] doubleValue];
	__weak UIPickerView *me = self;
	void (^finish)(void) = ^{
		UIPickerView *p = me;
		if (!p || !notify) return;
		if (MBPT()) fprintf(stderr, "[uikit-picker] select row %ld component %ld\n", (long)row, (long)c);
		id d = p->_delegate;
		if ([d respondsToSelector:@selector(pickerView:didSelectRow:inComponent:)]) [d pickerView:p didSelectRow:row inComponent:c];
		[p macbox_didSelect];
	};
	if (animated && fabs(from - row) > 0.01) {
		MBAnimateCustom(self, [NSString stringWithFormat:@"wheel%ld", (long)c], 0.25, YES, ^(double t) {
			UIPickerView *p = me;
			if (!p) return;
			p->_scroll[c] = @(from + (row - from) * t);
			[p setNeedsDisplay:YES];
		}, ^(BOOL f) { finish(); });
	} else {
		_scroll[c] = @((double)row);
		[self setNeedsDisplay:YES];
		finish();
	}
}
- (void)macbox_didSelect {}   // UIDatePicker's wheel overrides this
- (NSString *)macbox_title:(NSInteger)row component:(NSInteger)c
{
	id d = _delegate;
	if ([d respondsToSelector:@selector(pickerView:titleForRow:forComponent:)]) return [d pickerView:self titleForRow:row forComponent:c];
	if ([d respondsToSelector:@selector(pickerView:attributedTitleForRow:forComponent:)]) return [[d pickerView:self attributedTitleForRow:row forComponent:c] string];
	return @"?";
}
- (void)drawRect:(NSRect)dirty
{
	[self macbox_sync];
	CGContextRef c = UIGraphicsGetCurrentContext();
	NSRect b = [self bounds];
	MBDrawViewBackground(self, [self backgroundColor], dirty);
	CGFloat mid = NSMidY(b);
	CGFloat rh0 = [self macbox_rowHeight:0];
	MBFillRoundedRect(c, CGRectMake(8, mid - rh0 / 2, b.size.width - 16, rh0), 8, MBColor(118, 118, 128, 0.12));
	UIFont *f = [UIFont systemFontOfSize:21];
	for (NSInteger k = 0; k < [self numberOfComponents]; k++) {
		CGRect col = [self macbox_columnRect:k];
		CGFloat rh = [self macbox_rowHeight:k];
		NSInteger rows = [self numberOfRowsInComponent:k];
		double sc = [_scroll[k] doubleValue];
		NSInteger first = MAX(0, (NSInteger)floor(sc - mid / rh) - 1), last = MIN(rows - 1, (NSInteger)ceil(sc + mid / rh) + 1);
		for (NSInteger r = first; r <= last; r++) {
			CGFloat y = mid + (r - sc) * rh;
			CGFloat dist = fabs(y - mid) / mid;
			if (dist > 1) continue;
			NSString *t = MBTruncate([self macbox_title:r component:k] ?: @"", f, col.size.width - 8);
			CGSize s = MBTextSize(t, f);
			BOOL sel = fabs(y - mid) < rh / 2;
			UIColor *color = sel ? [UIColor blackColor] : [UIColor colorWithWhite:0 alpha:fmax(0.15, 0.55 * (1 - dist))];
			MBDrawText(t, f, color, CGPointMake(floor(CGRectGetMidX(col) - s.width / 2), floor(y - MBLineHeight(f) / 2)));
		}
	}
	// fade the top and bottom rows a little more, as the wheel curves away
	MBSetFill(c, [UIColor colorWithWhite:1 alpha:0.35]);
	CGContextFillRect(c, CGRectMake(0, 0, b.size.width, 18));
	CGContextFillRect(c, CGRectMake(0, b.size.height - 18, b.size.width, 18));
}
- (NSInteger)macbox_componentAt:(CGPoint)p
{
	for (NSInteger k = 0; k < [self numberOfComponents]; k++) if (CGRectContainsPoint(CGRectInset([self macbox_columnRect:k], -2, 0), p)) return k;
	return -1;
}
- (void)touchesBegan:(NSSet *)touches withEvent:(UIEvent *)event
{
	[self macbox_sync];
	CGPoint p = [[touches anyObject] locationInView:self];
	_dragComponent = [self macbox_componentAt:p];
	_dragStartY = p.y;
	_dragStartScroll = _dragComponent >= 0 ? [_scroll[_dragComponent] doubleValue] : 0;
	_dragged = NO;
	if (_dragComponent >= 0) MBAnimCancelCustom(self, [NSString stringWithFormat:@"wheel%ld", (long)_dragComponent]);
}
- (void)touchesMoved:(NSSet *)touches withEvent:(UIEvent *)event
{
	if (_dragComponent < 0) return;
	CGPoint p = [[touches anyObject] locationInView:self];
	if (!_dragged && fabs(p.y - _dragStartY) < 4) return;
	_dragged = YES;
	NSInteger rows = [self numberOfRowsInComponent:_dragComponent];
	double s = _dragStartScroll - (p.y - _dragStartY) / [self macbox_rowHeight:_dragComponent];
	_scroll[_dragComponent] = @(fmin(fmax(s, -0.4), rows - 0.6));
	[self setNeedsDisplay:YES];
}
- (void)touchesEnded:(NSSet *)touches withEvent:(UIEvent *)event
{
	NSInteger k = _dragComponent;
	_dragComponent = -1;
	if (k < 0) return;
	CGPoint p = [[touches anyObject] locationInView:self];
	NSInteger row;
	if (_dragged) row = (NSInteger)lround([_scroll[k] doubleValue]);
	else row = [_selected[k] integerValue] + (NSInteger)lround((p.y - NSMidY([self bounds])) / [self macbox_rowHeight:k]); // a tap on a row
	[self macbox_select:row component:k animated:YES notify:YES];
}
- (void)touchesCancelled:(NSSet *)touches withEvent:(UIEvent *)event
{
	NSInteger k = _dragComponent;
	_dragComponent = -1;
	if (k >= 0) [self macbox_select:[_selected[k] integerValue] component:k animated:YES notify:NO];
}
- (void)scrollWheel:(NSEvent *)e
{
	[self macbox_sync];
	CGPoint p = [self convertPoint:[e locationInWindow] fromView:nil];
	NSInteger k = [self macbox_componentAt:p];
	if (k < 0 || [e deltaY] == 0) return;
	[self macbox_select:[_selected[k] integerValue] - ([e deltaY] > 0 ? 1 : -1) component:k animated:YES notify:YES];
}
@end

// =============================================================================================
// UIDatePicker: a UIPickerView whose columns are computed from the mode.
@interface MBDateWheel : UIPickerView <UIPickerViewDataSource, UIPickerViewDelegate>
@property (nonatomic, weak) UIDatePicker *owner;
@end

@interface UIDatePicker ()
- (NSInteger)macbox_columns;
- (NSInteger)macbox_rows:(NSInteger)c;
- (NSString *)macbox_title:(NSInteger)row column:(NSInteger)c;
- (CGFloat)macbox_width:(NSInteger)c;
- (void)macbox_wheelChanged;
@end

@implementation MBDateWheel
- (NSInteger)numberOfComponentsInPickerView:(UIPickerView *)p { return [self.owner macbox_columns]; }
- (NSInteger)pickerView:(UIPickerView *)p numberOfRowsInComponent:(NSInteger)c { return [self.owner macbox_rows:c]; }
- (NSString *)pickerView:(UIPickerView *)p titleForRow:(NSInteger)r forComponent:(NSInteger)c { return [self.owner macbox_title:r column:c]; }
- (CGFloat)pickerView:(UIPickerView *)p widthForComponent:(NSInteger)c { return [self.owner macbox_width:c]; }
- (void)macbox_didSelect { [self.owner macbox_wheelChanged]; }
@end

// Calendar helpers with the API the June Foundation has (no -startOfDayForDate: and friends).
static NSDate *MBStartOfDay(NSCalendar *cal, NSDate *d)
{
	NSDateComponents *c = [cal components:NSCalendarUnitYear | NSCalendarUnitMonth | NSCalendarUnitDay fromDate:d];
	return [cal dateFromComponents:c];
}
static NSDate *MBAddDays(NSCalendar *cal, NSDate *d, NSInteger n)
{
	NSDateComponents *c = [NSDateComponents new];
	[c setDay:n];
	return [cal dateByAddingComponents:c toDate:d options:0];
}
static BOOL MBSameDay(NSCalendar *cal, NSDate *a, NSDate *b) { return [MBStartOfDay(cal, a) isEqualToDate:MBStartOfDay(cal, b)]; }

@implementation UIDatePicker {
	MBDateWheel *_wheel;
	UIDatePickerMode _mode;
	UIDatePickerStyle _style;
	NSDate *_date, *_min, *_max, *_dayZero;
	NSInteger _minuteInterval;
	NSTimeInterval _countDown;
	NSLocale *_locale;
	NSCalendar *_calendar;
	NSTimeZone *_tz;
	BOOL _syncing;
}
- (instancetype)initWithFrame:(CGRect)frame
{
	if (frame.size.height < 1) frame.size.height = 216;
	if (frame.size.width < 1) frame.size.width = 320;
	self = [super initWithFrame:frame];
	if (self) {
		_mode = UIDatePickerModeDateAndTime;
		_minuteInterval = 1;
		_date = [NSDate date];
		_countDown = 0;
		_wheel = [[MBDateWheel alloc] initWithFrame:[self bounds]];
		_wheel.owner = self;
		[_wheel setAutoresizingMask:NSViewWidthSizable | NSViewHeightSizable];
		[self addSubview:_wheel];
		[_wheel setDataSource:_wheel];
		[_wheel setDelegate:_wheel];
		[self macbox_reload];
	}
	return self;
}
- (instancetype)init { return [self initWithFrame:CGRectZero]; }
- (CGSize)intrinsicContentSize { return CGSizeMake(UIViewNoIntrinsicMetric, 216); }
- (NSCalendar *)calendar
{
	if (_calendar) return _calendar;
	// (the June Foundation returns nil from -initWithCalendarIdentifier:; the current calendar is Gregorian)
	NSCalendar *c = [[NSCalendar currentCalendar] copy] ?: [NSCalendar currentCalendar];
	if (_tz) [c setTimeZone:_tz];
	return c;
}
- (void)setCalendar:(NSCalendar *)c { _calendar = [c copy]; [self macbox_reload]; }
- (NSTimeZone *)timeZone { return _tz; }
- (void)setTimeZone:(NSTimeZone *)t { _tz = t; [self macbox_reload]; }
- (NSLocale *)locale { return _locale; }
- (void)setLocale:(NSLocale *)l { _locale = l; [_wheel setNeedsDisplay:YES]; }
- (UIDatePickerMode)datePickerMode { return _mode; }
- (void)setDatePickerMode:(UIDatePickerMode)m { _mode = m; [self macbox_reload]; }
- (UIDatePickerStyle)preferredDatePickerStyle { return _style; }
- (void)setPreferredDatePickerStyle:(UIDatePickerStyle)s { _style = s; }
- (UIDatePickerStyle)datePickerStyle { return UIDatePickerStyleWheels; }
- (NSDate *)date { return _date; }
- (void)setDate:(NSDate *)d { [self setDate:d animated:NO]; }
- (void)setDate:(NSDate *)d animated:(BOOL)a { _date = [self macbox_clamp:d ?: [NSDate date]]; [self macbox_syncWheels:a]; }
- (NSDate *)minimumDate { return _min; }
- (void)setMinimumDate:(NSDate *)d { _min = d; _date = [self macbox_clamp:_date]; [self macbox_reload]; }
- (NSDate *)maximumDate { return _max; }
- (void)setMaximumDate:(NSDate *)d { _max = d; _date = [self macbox_clamp:_date]; [self macbox_reload]; }
- (NSInteger)minuteInterval { return _minuteInterval; }
- (void)setMinuteInterval:(NSInteger)i { _minuteInterval = (i >= 1 && i <= 30 && 60 % i == 0) ? i : 1; [self macbox_reload]; }
- (NSTimeInterval)countDownDuration { return _countDown; }
- (void)setCountDownDuration:(NSTimeInterval)t { _countDown = fmin(fmax(t, 60), 23 * 3600 + 59 * 60); [self macbox_syncWheels:NO]; }
- (NSDate *)macbox_clamp:(NSDate *)d
{
	if (_min && [d compare:_min] == NSOrderedAscending) d = _min;
	if (_max && [d compare:_max] == NSOrderedDescending) d = _max;
	return d;
}

// Columns per mode:
//   Date:           month (1-12), day (1-31), year (1900-2100)
//   Time:           hour (1-12), minute, AM/PM
//   DateAndTime:    day (+-1000 days around today), hour, minute, AM/PM
//   CountDownTimer: hours (0-23), minutes
//   YearAndMonth:   month, year
- (NSInteger)macbox_columns
{
	switch (_mode) {
	case UIDatePickerModeDate: return 3;
	case UIDatePickerModeTime: return 3;
	case UIDatePickerModeDateAndTime: return 4;
	case UIDatePickerModeCountDownTimer: return 2;
	case UIDatePickerModeYearAndMonth: return 2;
	}
	return 0;
}
- (NSString *)macbox_kind:(NSInteger)c
{
	switch (_mode) {
	case UIDatePickerModeDate: return @[@"month", @"day", @"year"][c];
	case UIDatePickerModeTime: return @[@"hour", @"minute", @"ampm"][c];
	case UIDatePickerModeDateAndTime: return @[@"days", @"hour", @"minute", @"ampm"][c];
	case UIDatePickerModeCountDownTimer: return @[@"cdhours", @"cdminutes"][c];
	case UIDatePickerModeYearAndMonth: return @[@"month", @"year"][c];
	}
	return @"";
}
- (NSInteger)macbox_rows:(NSInteger)c
{
	NSString *k = [self macbox_kind:c];
	if ([k isEqual:@"month"]) return 12;
	if ([k isEqual:@"day"]) return 31;
	if ([k isEqual:@"year"]) return 201;
	if ([k isEqual:@"hour"]) return 12;
	if ([k isEqual:@"minute"]) return 60 / _minuteInterval;
	if ([k isEqual:@"ampm"]) return 2;
	if ([k isEqual:@"days"]) return 2001;
	if ([k isEqual:@"cdhours"]) return 24;
	if ([k isEqual:@"cdminutes"]) return 60 / _minuteInterval;
	return 0;
}
- (CGFloat)macbox_width:(NSInteger)c
{
	NSString *k = [self macbox_kind:c];
	if ([k isEqual:@"days"]) return 150;
	if ([k isEqual:@"month"]) return _mode == UIDatePickerModeDate ? 140 : 0;
	if ([k isEqual:@"ampm"]) return 60;
	return 0;
}
- (NSString *)macbox_title:(NSInteger)row column:(NSInteger)c
{
	NSString *k = [self macbox_kind:c];
	if ([k isEqual:@"month"]) {
		NSDateFormatter *f = [NSDateFormatter new];
		if (_locale) [f setLocale:_locale];
		NSArray *names = [f monthSymbols];
		return row < (NSInteger)[names count] ? names[row] : [NSString stringWithFormat:@"%ld", (long)row + 1];
	}
	if ([k isEqual:@"day"]) return [NSString stringWithFormat:@"%ld", (long)row + 1];
	if ([k isEqual:@"year"]) return [NSString stringWithFormat:@"%ld", (long)row + 1900];
	if ([k isEqual:@"hour"]) return [NSString stringWithFormat:@"%ld", (long)row + 1];
	if ([k isEqual:@"minute"] || [k isEqual:@"cdminutes"]) return [NSString stringWithFormat:@"%02ld%@", (long)(row * _minuteInterval), [k isEqual:@"cdminutes"] ? @" min" : @""];
	if ([k isEqual:@"ampm"]) return row == 0 ? @"AM" : @"PM";
	if ([k isEqual:@"cdhours"]) return [NSString stringWithFormat:@"%ld %@", (long)row, row == 1 ? @"hour" : @"hours"];
	if ([k isEqual:@"days"]) {
		NSDate *d = MBAddDays([self calendar], _dayZero, row - 1000);
		if (MBSameDay([self calendar], d, [NSDate date])) return @"Today";
		NSDateFormatter *f = [NSDateFormatter new];
		[f setDateFormat:@"EEE MMM d"];
		[f setTimeZone:[[self calendar] timeZone]];
		return [f stringFromDate:d];
	}
	return @"";
}
- (void)macbox_reload
{
	_dayZero = MBStartOfDay([self calendar], [NSDate date]);
	[_wheel reloadAllComponents];
	[self macbox_syncWheels:NO];
}
// date -> wheel rows
- (void)macbox_syncWheels:(BOOL)animated
{
	NSCalendar *cal = [self calendar];
	NSDateComponents *dc = [cal components:NSCalendarUnitYear | NSCalendarUnitMonth | NSCalendarUnitDay | NSCalendarUnitHour | NSCalendarUnitMinute fromDate:_date];
	_syncing = YES;
	for (NSInteger c = 0; c < [self macbox_columns]; c++) {
		NSString *k = [self macbox_kind:c];
		NSInteger row = 0;
		if ([k isEqual:@"month"]) row = [dc month] - 1;
		else if ([k isEqual:@"day"]) row = [dc day] - 1;
		else if ([k isEqual:@"year"]) row = [dc year] - 1900;
		else if ([k isEqual:@"hour"]) row = ([dc hour] + 11) % 12;
		else if ([k isEqual:@"minute"]) row = [dc minute] / _minuteInterval;
		else if ([k isEqual:@"ampm"]) row = [dc hour] >= 12;
		else if ([k isEqual:@"days"]) row = 1000 + [[cal components:NSCalendarUnitDay fromDate:_dayZero toDate:MBStartOfDay(cal, _date) options:0] day];
		else if ([k isEqual:@"cdhours"]) row = (NSInteger)(_countDown / 3600);
		else if ([k isEqual:@"cdminutes"]) row = ((NSInteger)_countDown % 3600) / 60 / _minuteInterval;
		[_wheel selectRow:row inComponent:c animated:animated];
	}
	_syncing = NO;
}
// wheel rows -> date (UIControlEventValueChanged)
- (void)macbox_wheelChanged
{
	if (_syncing) return;
	NSCalendar *cal = [self calendar];
	NSDateComponents *dc = [cal components:NSCalendarUnitYear | NSCalendarUnitMonth | NSCalendarUnitDay | NSCalendarUnitHour | NSCalendarUnitMinute fromDate:_date];
	NSInteger hour12 = ([dc hour] + 11) % 12 + 1;
	BOOL pm = [dc hour] >= 12;
	NSDate *dayBase = nil;
	for (NSInteger c = 0; c < [self macbox_columns]; c++) {
		NSString *k = [self macbox_kind:c];
		NSInteger row = [_wheel selectedRowInComponent:c];
		if ([k isEqual:@"month"]) [dc setMonth:row + 1];
		else if ([k isEqual:@"day"]) [dc setDay:row + 1];
		else if ([k isEqual:@"year"]) [dc setYear:row + 1900];
		else if ([k isEqual:@"hour"]) hour12 = row + 1;
		else if ([k isEqual:@"minute"]) [dc setMinute:row * _minuteInterval];
		else if ([k isEqual:@"ampm"]) pm = row == 1;
		else if ([k isEqual:@"days"]) dayBase = MBAddDays(cal, _dayZero, row - 1000);
	}
	if (_mode == UIDatePickerModeCountDownTimer) {
		_countDown = fmax(60, [_wheel selectedRowInComponent:0] * 3600 + [_wheel selectedRowInComponent:1] * _minuteInterval * 60);
	} else {
		if (dayBase) {
			NSDateComponents *db = [cal components:NSCalendarUnitYear | NSCalendarUnitMonth | NSCalendarUnitDay fromDate:dayBase];
			[dc setYear:[db year]]; [dc setMonth:[db month]]; [dc setDay:[db day]];
		}
		if (_mode != UIDatePickerModeDate && _mode != UIDatePickerModeYearAndMonth) [dc setHour:(hour12 % 12) + (pm ? 12 : 0)];
		// clamp the day to the month's length (31 February -> 28/29), Gregorian rules
		static const int mdays[12] = {31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31};
		NSInteger y = [dc year], mo = [dc month];
		NSInteger days = mo >= 1 && mo <= 12 ? mdays[mo - 1] : 31;
		if (mo == 2 && ((y % 4 == 0 && y % 100 != 0) || y % 400 == 0)) days = 29;
		if ([dc day] > days) [dc setDay:days];
		NSDate *d = [self macbox_clamp:[cal dateFromComponents:dc]];
		_date = d;
		[self macbox_syncWheels:YES];
	}
	if (MBPT()) fprintf(stderr, "[uikit-picker] date picker value %s\n", [[_date description] UTF8String]);
	[self sendActionsForControlEvents:UIControlEventValueChanged];
}
@end
