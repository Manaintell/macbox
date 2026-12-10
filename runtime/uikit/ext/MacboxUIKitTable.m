// MacboxUIKitTable.m - compiled INTO UIKit.framework by runtime/uikit/build-uikit.sh.
//
// UITableView, UITableViewCell, UITableViewHeaderFooterView, UITableViewController, swipe
// actions and UIListContentConfiguration for Darling's UIKit (0f49f030). Clean-room, from
// Apple's public UIKit documentation:
//   - UITableView is a UIScrollView (MacboxUIKitTouch.m): content is laid out top to bottom
//     (table header, then per section: header, rows, footer, then table footer); only rows that
//     intersect the visible bounds have cells, which are dequeued from per-identifier reuse queues
//     (registerClass:/registerNib: or the data source's own alloc), and re-tiled on every scroll.
//   - Row heights: rowHeight, or the delegate's, or UITableViewAutomaticDimension, which measures
//     a row the first time it is shown (Auto Layout content via systemLayoutSizeFittingSize:,
//     else the default cell styles' label sizes) and uses the estimate until then.
//   - Touch: a tap (no drag) on a row highlights it on touch-down and selects it on touch-up
//     through willSelect/didSelect; a horizontal swipe to the left on a row reveals its trailing
//     swipe actions or the Delete confirmation; in editing mode each row shows the delete control.
//   - insert/delete rows and sections check the data source's new counts as UIKit does and raise
//     NSInternalInconsistencyException ("Invalid update") on a mismatch; selection is remapped.
// MACBOX_UIKIT_TRACE=table prints reloads, dequeues, selection and updates.
#import "MacboxUIKitInternal.h"
#import <UIKit/UITableView.h>
#import <UIKit/UINib.h>

const CGFloat UITableViewAutomaticDimension = -1;
static BOOL MBTT(void) { return MacboxUIKitTrace("table"); }

// ---------------------------------------------------------------------------------------------
@implementation NSIndexPath (UIKitAdditions)
+ (instancetype)indexPathForRow:(NSInteger)row inSection:(NSInteger)section
{
	NSUInteger idx[2] = {(NSUInteger)section, (NSUInteger)row};
	return [self indexPathWithIndexes:idx length:2];
}
+ (instancetype)indexPathForItem:(NSInteger)item inSection:(NSInteger)section { return [self indexPathForRow:item inSection:section]; }
- (NSInteger)section { return [self length] > 0 ? (NSInteger)[self indexAtPosition:0] : NSNotFound; }
- (NSInteger)row { return [self length] > 1 ? (NSInteger)[self indexAtPosition:1] : NSNotFound; }
- (NSInteger)item { return [self row]; }
@end

static NSNumber *MBKey(NSInteger s, NSInteger r) { return @(((long long)s << 32) | (long long)(r & 0xffffffff)); }
static NSIndexPath *MBPath(NSNumber *k) { long long v = [k longLongValue]; return [NSIndexPath indexPathForRow:(NSInteger)(int)(v & 0xffffffff) inSection:(NSInteger)(v >> 32)]; }
static NSNumber *MBKeyOf(NSIndexPath *p) { return MBKey([p section], [p row]); }

// ---------------------------------------------------------------------------------------------
@implementation UIListContentConfiguration {
	NSInteger _kind; // 0 cell, 1 subtitle, 2 value, 3 grouped header, 4 plain header
}
+ (instancetype)macbox:(NSInteger)k { UIListContentConfiguration *c = [self new]; c->_kind = k; return c; }
+ (instancetype)cellConfiguration { return [self macbox:0]; }
+ (instancetype)subtitleCellConfiguration { return [self macbox:1]; }
+ (instancetype)valueCellConfiguration { return [self macbox:2]; }
+ (instancetype)groupedHeaderConfiguration { return [self macbox:3]; }
+ (instancetype)plainHeaderConfiguration { return [self macbox:4]; }
- (NSInteger)macbox_kind { return _kind; }
- (id)copyWithZone:(NSZone *)z
{
	UIListContentConfiguration *c = [[self class] macbox:_kind];
	c.text = self.text; c.secondaryText = self.secondaryText; c.image = self.image; c.macbox_textColor = self.macbox_textColor;
	return c;
}
@end

// ---------------------------------------------------------------------------------------------
@implementation UIContextualAction {
	UIContextualActionStyle _style;
	UIContextualActionHandler _handler;
	NSString *_title;
	UIColor *_bg;
	UIImage *_image;
}
+ (instancetype)contextualActionWithStyle:(UIContextualActionStyle)style title:(NSString *)title handler:(UIContextualActionHandler)handler
{
	UIContextualAction *a = [self new];
	a->_style = style; a->_title = [title copy]; a->_handler = [handler copy];
	return a;
}
- (UIContextualActionStyle)style { return _style; }
- (UIContextualActionHandler)handler { return _handler; }
- (NSString *)title { return _title; }
- (void)setTitle:(NSString *)t { _title = [t copy]; }
- (UIColor *)backgroundColor { return _bg ?: (_style == UIContextualActionStyleDestructive ? [UIColor systemRedColor] : [UIColor systemGrayColor]); }
- (void)setBackgroundColor:(UIColor *)c { _bg = c; }
- (UIImage *)image { return _image; }
- (void)setImage:(UIImage *)i { _image = i; }
@end

@implementation UISwipeActionsConfiguration {
	NSArray *_actions;
	BOOL _full;
}
+ (instancetype)configurationWithActions:(NSArray *)actions { UISwipeActionsConfiguration *c = [self new]; c->_actions = [actions copy]; c->_full = YES; return c; }
- (NSArray *)actions { return _actions; }
- (BOOL)performsFirstActionWithFullSwipe { return _full; }
- (void)setPerformsFirstActionWithFullSwipe:(BOOL)v { _full = v; }
@end

// ---------------------------------------------------------------------------------------------
// The red minus circle shown on the left of a row in editing mode, and a revealed action button.
@interface MBRowControl : UIControl
@property (nonatomic) int kind;            // 0 delete control, 1 action button
@property (nonatomic, copy) NSString *title;
@property (nonatomic, strong) UIColor *color;
@property (nonatomic, strong) id payload;  // UIContextualAction, or nil for Delete
@end
@implementation MBRowControl
- (void)drawRect:(NSRect)r
{
	CGContextRef c = UIGraphicsGetCurrentContext();
	NSRect b = [self bounds];
	if (self.kind == 0) {
		CGRect circle = CGRectMake(floor(NSMidX(b)) - 11, floor(NSMidY(b)) - 11, 22, 22);
		MBSetFill(c, [UIColor systemRedColor]);
		CGContextFillEllipseInRect(c, circle);
		MBSetFill(c, [UIColor whiteColor]);
		CGContextFillRect(c, CGRectMake(circle.origin.x + 5, circle.origin.y + 10, 12, 2));
		return;
	}
	MBSetFill(c, [self isHighlighted] ? [self.color colorWithAlphaComponent:0.7] : self.color);
	CGContextFillRect(c, b);
	UIFont *f = [UIFont systemFontOfSize:15];
	NSString *t = MBTruncate(self.title ?: @"", f, b.size.width - 8);
	CGSize s = MBTextSize(t, f);
	MBDrawText(t, f, [UIColor whiteColor], CGPointMake(floor((b.size.width - s.width) / 2), floor((b.size.height - s.height) / 2)));
}
@end

@interface UITableView ()
- (void)macbox_editControlTapped:(MBRowControl *)c;
- (void)macbox_actionTapped:(MBRowControl *)c;
- (UITableViewCellEditingStyle)macbox_editingStyleFor:(NSIndexPath *)p;
@end

// =============================================================================================
@implementation UITableViewCell {
	UITableViewCellStyle _style;
	NSString *_reuseId;
	UIView *_contentView;
	UILabel *_textLabel, *_detailTextLabel;
	UIImageView *_imageView;
	UIView *_backgroundView, *_selectedBackgroundView, *_accessoryView, *_editingAccessoryView;
	UITableViewCellSelectionStyle _selectionStyle;
	UITableViewCellAccessoryType _accessory, _editingAccessory;
	BOOL _selected, _highlighted, _editing, _reorder, _noIndent;
	NSInteger _indent;
	CGFloat _indentWidth;
	UIEdgeInsets _sepInset;
	BOOL _sepInsetSet;
	MBRowControl *_editControl;
	NSArray *_actionButtons;
	id _config;
@public
	__weak UITableView *_table;
	BOOL _hideSeparator;
	NSInteger _sectionIndex;
}
- (instancetype)initWithStyle:(UITableViewCellStyle)style reuseIdentifier:(NSString *)rid
{
	self = [super initWithFrame:CGRectMake(0, 0, 320, 44)];
	if (self) {
		_style = style;
		_reuseId = [rid copy];
		_indentWidth = 10;
		_selectionStyle = UITableViewCellSelectionStyleDefault;
		_contentView = [[UIView alloc] initWithFrame:[self bounds]];
		[_contentView setAutoresizingMask:NSViewWidthSizable | NSViewHeightSizable];
		[self addSubview:_contentView];
		[self setBackgroundColor:[UIColor whiteColor]];
	}
	return self;
}
- (instancetype)initWithFrame:(CGRect)frame
{
	self = [self initWithStyle:UITableViewCellStyleDefault reuseIdentifier:nil];
	if (self && frame.size.width > 0) [self setFrame:frame];
	return self;
}
- (NSString *)reuseIdentifier { return _reuseId; }
- (void)macbox_setReuseIdentifier:(NSString *)r { if (!_reuseId) _reuseId = [r copy]; }
- (UIView *)contentView { return _contentView; }
- (UILabel *)textLabel
{
	if (_textLabel == nil) {
		_textLabel = [[UILabel alloc] initWithFrame:CGRectZero];
		if (_style == UITableViewCellStyleValue2) { [_textLabel setFont:[UIFont boldSystemFontOfSize:12]]; [_textLabel setTextColor:[UIColor systemBlueColor]]; [_textLabel setTextAlignment:NSTextAlignmentRight]; }
		else [_textLabel setFont:[UIFont systemFontOfSize:17]];
		[_contentView addSubview:_textLabel];
		[self setNeedsLayout];
	}
	return _textLabel;
}
- (UILabel *)detailTextLabel
{
	if (_style == UITableViewCellStyleDefault) return nil;
	if (_detailTextLabel == nil) {
		_detailTextLabel = [[UILabel alloc] initWithFrame:CGRectZero];
		switch (_style) {
		case UITableViewCellStyleValue1: [_detailTextLabel setFont:[UIFont systemFontOfSize:17]]; [_detailTextLabel setTextColor:[UIColor secondaryLabelColor]]; [_detailTextLabel setTextAlignment:NSTextAlignmentRight]; break;
		case UITableViewCellStyleValue2: [_detailTextLabel setFont:[UIFont systemFontOfSize:15]]; break;
		default: [_detailTextLabel setFont:[UIFont systemFontOfSize:12]]; break;
		}
		[_contentView addSubview:_detailTextLabel];
		[self setNeedsLayout];
	}
	return _detailTextLabel;
}
- (UIImageView *)imageView
{
	if (_imageView == nil) {
		_imageView = [[UIImageView alloc] initWithFrame:CGRectZero];
		[_imageView setContentMode:UIViewContentModeScaleAspectFit];
		[_contentView addSubview:_imageView];
		[self setNeedsLayout];
	}
	return _imageView;
}
- (UIView *)backgroundView { return _backgroundView; }
- (void)setBackgroundView:(UIView *)v { [_backgroundView removeFromSuperview]; _backgroundView = v; if (v) [self insertSubview:v atIndex:0]; [self setNeedsLayout]; }
- (UIView *)selectedBackgroundView { return _selectedBackgroundView; }
- (void)setSelectedBackgroundView:(UIView *)v { [_selectedBackgroundView removeFromSuperview]; _selectedBackgroundView = v; [self setNeedsLayout]; }
- (UITableViewCellSelectionStyle)selectionStyle { return _selectionStyle; }
- (void)setSelectionStyle:(UITableViewCellSelectionStyle)s { _selectionStyle = s; [self setNeedsDisplay:YES]; }
- (BOOL)isSelected { return _selected; }
- (void)setSelected:(BOOL)s { [self setSelected:s animated:NO]; }
- (void)setSelected:(BOOL)s animated:(BOOL)a { _selected = s; [self macbox_updateSelection]; }
- (BOOL)isHighlighted { return _highlighted; }
- (void)setHighlighted:(BOOL)h { [self setHighlighted:h animated:NO]; }
- (void)setHighlighted:(BOOL)h animated:(BOOL)a { _highlighted = h; [self macbox_updateSelection]; }
- (void)macbox_updateSelection
{
	BOOL on = (_selected || _highlighted) && _selectionStyle != UITableViewCellSelectionStyleNone;
	if (_selectedBackgroundView) {
		if (on && [_selectedBackgroundView superview] != self) { [_selectedBackgroundView setFrame:[self bounds]]; [self insertSubview:_selectedBackgroundView aboveSubview:_backgroundView ?: nil]; if (!_backgroundView) [self insertSubview:_selectedBackgroundView atIndex:0]; }
		else if (!on) [_selectedBackgroundView removeFromSuperview];
	}
	for (UILabel *l in @[_textLabel ?: (id)[NSNull null], _detailTextLabel ?: (id)[NSNull null]]) if ([l isKindOfClass:[UILabel class]]) [l setHighlighted:on];
	[self setNeedsDisplay:YES];
	[_contentView setNeedsDisplay:YES];
}
- (UITableViewCellEditingStyle)editingStyle { UITableView *t = _table; NSIndexPath *p = [t indexPathForCell:self]; return p ? [t macbox_editingStyleFor:p] : UITableViewCellEditingStyleDelete; }
- (BOOL)showsReorderControl { return _reorder; }
- (void)setShowsReorderControl:(BOOL)v { _reorder = v; }
- (BOOL)shouldIndentWhileEditing { return !_noIndent; }
- (void)setShouldIndentWhileEditing:(BOOL)v { _noIndent = !v; }
- (UITableViewCellAccessoryType)accessoryType { return _accessory; }
- (void)setAccessoryType:(UITableViewCellAccessoryType)a { _accessory = a; [self setNeedsLayout]; [self setNeedsDisplay:YES]; }
- (UIView *)accessoryView { return _accessoryView; }
- (void)setAccessoryView:(UIView *)v { [_accessoryView removeFromSuperview]; _accessoryView = v; if (v) [self addSubview:v]; [self setNeedsLayout]; }
- (UITableViewCellAccessoryType)editingAccessoryType { return _editingAccessory; }
- (void)setEditingAccessoryType:(UITableViewCellAccessoryType)a { _editingAccessory = a; [self setNeedsLayout]; }
- (UIView *)editingAccessoryView { return _editingAccessoryView; }
- (void)setEditingAccessoryView:(UIView *)v { _editingAccessoryView = v; }
- (NSInteger)indentationLevel { return _indent; }
- (void)setIndentationLevel:(NSInteger)l { _indent = l; [self setNeedsLayout]; }
- (CGFloat)indentationWidth { return _indentWidth; }
- (void)setIndentationWidth:(CGFloat)w { _indentWidth = w; [self setNeedsLayout]; }
- (UIEdgeInsets)separatorInset
{
	if (_sepInsetSet) return _sepInset;
	UITableView *t = _table;
	UIEdgeInsets i = t ? [t separatorInset] : UIEdgeInsetsMake(0, 16, 0, 0);
	if ([_imageView image]) i.left = [self macbox_textX];
	return i;
}
- (void)setSeparatorInset:(UIEdgeInsets)i { _sepInset = i; _sepInsetSet = YES; [self setNeedsDisplay:YES]; }
- (BOOL)isEditing { return _editing; }
- (void)setEditing:(BOOL)e { [self setEditing:e animated:NO]; }
- (void)setEditing:(BOOL)e animated:(BOOL)a
{
	if (_editing == e) return;
	_editing = e;
	if (!e) [self macbox_hideActions];
	[self setNeedsLayout];
	[self setNeedsDisplay:YES];
}
- (BOOL)showingDeleteConfirmation { return [_actionButtons count] > 0; }
- (void)prepareForReuse
{
	_selected = _highlighted = NO;
	[self macbox_hideActions];
	[self macbox_updateSelection];
}
- (UIListContentConfiguration *)defaultContentConfiguration
{
	switch (_style) {
	case UITableViewCellStyleSubtitle: return [UIListContentConfiguration subtitleCellConfiguration];
	case UITableViewCellStyleValue1: return [UIListContentConfiguration valueCellConfiguration];
	default: return [UIListContentConfiguration cellConfiguration];
	}
}
- (id)contentConfiguration { return _config; }
- (void)setContentConfiguration:(id)config
{
	_config = [config copy];
	if (![config isKindOfClass:[UIListContentConfiguration class]]) return;
	UIListContentConfiguration *c = config;
	NSInteger kind = [c macbox_kind];
	if ((kind == 1 && _style != UITableViewCellStyleSubtitle) || (kind == 2 && _style != UITableViewCellStyleValue1)) {
		_style = kind == 1 ? UITableViewCellStyleSubtitle : UITableViewCellStyleValue1;
		[_detailTextLabel removeFromSuperview]; _detailTextLabel = nil;
	}
	[[self textLabel] setText:c.text];
	if (c.macbox_textColor) [[self textLabel] setTextColor:c.macbox_textColor];
	if (_style != UITableViewCellStyleDefault) [[self detailTextLabel] setText:c.secondaryText];
	if (c.image || _imageView) [[self imageView] setImage:c.image];
	[self setNeedsLayout];
}

// --- layout -----------------------------------------------------------------------------------
- (CGFloat)macbox_accessoryWidth
{
	UIView *av = _editing ? (_editingAccessoryView ?: nil) : _accessoryView;
	UITableViewCellAccessoryType at = _editing ? _editingAccessory : _accessory;
	if (av) return [av frame].size.width + 16 + 8;
	switch (at) {
	case UITableViewCellAccessoryDisclosureIndicator: return 34;
	case UITableViewCellAccessoryCheckmark: return 40;
	case UITableViewCellAccessoryDetailButton: case UITableViewCellAccessoryDetailDisclosureButton: return 48;
	default: return 0;
	}
}
- (CGFloat)macbox_editIndent { return _editing && !_noIndent && [self editingStyle] != UITableViewCellEditingStyleNone ? 38 : 0; }
- (CGFloat)macbox_textX
{
	CGFloat x = 16 + _indent * _indentWidth;
	UIImage *img = [_imageView image];
	if (img) x += fmin([img size].width, 40) + 16;
	return x + [self macbox_editIndent];
}
- (void)layoutSubviews
{
	NSRect b = [self bounds];
	CGFloat indent = [self macbox_editIndent], accW = [self macbox_accessoryWidth];
	[_backgroundView setFrame:b];
	[_selectedBackgroundView setFrame:b];
	[_contentView setFrame:NSMakeRect(indent, 0, fmax(0, b.size.width - indent - accW), b.size.height)];
	UIView *av = _editing ? _editingAccessoryView : _accessoryView;
	if (av) { NSRect f = [av frame]; f.origin = NSMakePoint(b.size.width - 16 - f.size.width, floor((b.size.height - f.size.height) / 2)); [av setFrame:f]; if ([av superview] != self) [self addSubview:av]; }
	if (indent > 0) {
		if (!_editControl) {
			_editControl = [[MBRowControl alloc] initWithFrame:CGRectZero];
			_editControl.kind = 0;
			[_editControl addTarget:_table action:@selector(macbox_editControlTapped:) forControlEvents:UIControlEventTouchUpInside];
		}
		[_editControl setFrame:NSMakeRect(0, 0, 44, b.size.height)];
		if ([_editControl superview] != self) [self addSubview:_editControl];
	} else [_editControl removeFromSuperview];
	// default styles inside the content view
	NSRect cb = [_contentView bounds];
	CGFloat x = 16 + _indent * _indentWidth, right = cb.size.width - (accW > 0 ? 0 : 16), W = cb.size.width, H = cb.size.height;
	UIImage *img = [_imageView image];
	if (img) {
		CGSize s = [img size];
		CGFloat iw = fmin(s.width, 40), ih = fmin(s.height, H - 8);
		if (s.width > 0 && s.height > 0) { CGFloat k = fmin(iw / s.width, ih / s.height); iw = s.width * k; ih = s.height * k; }
		[_imageView setFrame:NSMakeRect(x, floor((H - ih) / 2), iw, ih)];
		x += fmin(s.width, 40) + 16;
	} else if (_imageView) [_imageView setFrame:NSZeroRect];
	(void)W;
	UILabel *tl = _textLabel, *dl = _detailTextLabel;
	BOOL hasDetail = dl && [[dl text] length];
	switch (_style) {
	case UITableViewCellStyleValue1: {
		CGFloat dw = hasDetail ? fmin([dl sizeThatFits:CGSizeMake(1e6, H)].width, (right - x) * 0.6) : 0;
		[dl setFrame:NSMakeRect(right - dw, 0, dw, H)];
		[tl setFrame:NSMakeRect(x, 0, fmax(0, right - x - dw - (dw > 0 ? 8 : 0)), H)];
		break;
	}
	case UITableViewCellStyleValue2:
		[tl setFrame:NSMakeRect(x, 0, 67, H)];
		[dl setFrame:NSMakeRect(x + 73, 0, fmax(0, right - x - 73), H)];
		break;
	case UITableViewCellStyleSubtitle: {
		CGFloat th = tl ? MBLineHeight([tl font]) : 0, dh = hasDetail ? MBLineHeight([dl font]) : 0;
		if (tl && [tl numberOfLines] != 1) th = [tl sizeThatFits:CGSizeMake(right - x, 1e6)].height;
		if (hasDetail && [dl numberOfLines] != 1) dh = [dl sizeThatFits:CGSizeMake(right - x, 1e6)].height;
		CGFloat y = floor((H - th - dh - (hasDetail ? 2 : 0)) / 2);
		[tl setFrame:NSMakeRect(x, y, fmax(0, right - x), th)];
		[dl setFrame:NSMakeRect(x, y + th + 2, fmax(0, right - x), dh)];
		break;
	}
	default:
		[tl setFrame:NSMakeRect(x, 0, fmax(0, right - x), H)];
		break;
	}
	// revealed actions sit on the right, over the content
	CGFloat ax = b.size.width;
	for (MBRowControl *btn in [_actionButtons reverseObjectEnumerator]) { (void)btn; }
	for (MBRowControl *btn in _actionButtons) {
		CGFloat w = fmax(74, MBTextSize(btn.title ?: @"", [UIFont systemFontOfSize:15]).width + 24);
		ax -= w;
		[btn setFrame:NSMakeRect(ax, 0, w, b.size.height)];
	}
}
- (CGFloat)macbox_fittingHeightForWidth:(CGFloat)width
{
	NSRect f = [self frame];
	if (f.size.width != width) { f.size.width = width; [self setFrame:f]; }
	[self layoutSubviews];
	BOOL autolayout = NO;
	for (NSView *v in [_contentView subviews]) if ([v isKindOfClass:[UIView class]] && ![v translatesAutoresizingMaskIntoConstraints]) { autolayout = YES; break; }
	if (autolayout) {
		CGSize s = [_contentView systemLayoutSizeFittingSize:CGSizeMake([_contentView frame].size.width, 0) withHorizontalFittingPriority:1000 verticalFittingPriority:50];
		return fmax(44, ceil(s.height));
	}
	CGFloat w = [_contentView frame].size.width - [self macbox_textX] - 16;
	CGFloat h = 0;
	if (_textLabel && [[_textLabel text] length]) h += [_textLabel numberOfLines] == 1 ? MBLineHeight([_textLabel font]) : [_textLabel sizeThatFits:CGSizeMake(w, 1e6)].height;
	if (_style == UITableViewCellStyleSubtitle && [[_detailTextLabel text] length])
		h += 2 + ([_detailTextLabel numberOfLines] == 1 ? MBLineHeight([_detailTextLabel font]) : [_detailTextLabel sizeThatFits:CGSizeMake(w, 1e6)].height);
	if ([_imageView image]) h = fmax(h, fmin([[_imageView image] size].height, 60));
	return fmax(44, ceil(h + 22));
}

// --- drawing ----------------------------------------------------------------------------------
- (void)drawRect:(NSRect)dirty
{
	CGContextRef c = UIGraphicsGetCurrentContext();
	NSRect b = [self bounds];
	BOOL on = (_selected || _highlighted) && _selectionStyle != UITableViewCellSelectionStyleNone && !_selectedBackgroundView;
	UIColor *bg = on ? [UIColor systemGray4Color] : [self backgroundColor];
	if (bg) { MBSetFill(c, bg); CGContextFillRect(c, b); }
	UITableView *t = _table;
	if (!_hideSeparator && (t == nil || [t separatorStyle] != UITableViewCellSeparatorStyleNone)) {
		UIEdgeInsets si = [self separatorInset];
		MBSetFill(c, [t separatorColor] ?: [UIColor opaqueSeparatorColor]);
		CGContextFillRect(c, CGRectMake(si.left, b.size.height - 0.5, b.size.width - si.left - si.right, 0.5));
	}
	UITableViewCellAccessoryType at = _editing ? _editingAccessory : _accessory;
	if ((_editing ? _editingAccessoryView : _accessoryView) || [_actionButtons count]) return;
	CGFloat cy = floor(b.size.height / 2), rx = b.size.width - 16;
	if (at == UITableViewCellAccessoryDisclosureIndicator || at == UITableViewCellAccessoryDetailDisclosureButton) {
		MBSetStroke(c, [UIColor systemGray3Color]);
		CGContextSetLineWidth(c, 2.5);
		CGContextBeginPath(c);
		CGContextMoveToPoint(c, rx - 7, cy - 7); CGContextAddLineToPoint(c, rx, cy); CGContextAddLineToPoint(c, rx - 7, cy + 7);
		CGContextStrokePath(c);
	} else if (at == UITableViewCellAccessoryCheckmark) {
		MBSetStroke(c, MBTintColor(self));
		CGContextSetLineWidth(c, 2.5);
		CGContextBeginPath(c);
		CGContextMoveToPoint(c, rx - 16, cy); CGContextAddLineToPoint(c, rx - 10, cy + 6); CGContextAddLineToPoint(c, rx, cy - 8);
		CGContextStrokePath(c);
	}
	if (at == UITableViewCellAccessoryDetailButton || at == UITableViewCellAccessoryDetailDisclosureButton) {
		CGFloat ix = at == UITableViewCellAccessoryDetailButton ? rx - 22 : rx - 36;
		MBSetStroke(c, MBTintColor(self));
		CGContextSetLineWidth(c, 1.5);
		CGContextStrokeEllipseInRect(c, CGRectMake(ix, cy - 11, 22, 22));
		MBDrawText(@"i", [UIFont boldSystemFontOfSize:15], MBTintColor(self), CGPointMake(ix + 9, cy - 9));
	}
}

// --- revealed actions (swipe to delete / editing delete confirmation) -------------------------
- (void)macbox_showActions:(NSArray *)controls
{
	[self macbox_hideActions];
	_actionButtons = controls;
	for (MBRowControl *b in controls) [self addSubview:b];
	[self layoutSubviews];
	[self setNeedsDisplay:YES];
}
- (void)macbox_hideActions
{
	for (NSView *b in _actionButtons) [b removeFromSuperview];
	_actionButtons = nil;
	[self setNeedsDisplay:YES];
}
@end

// =============================================================================================
@implementation UITableViewHeaderFooterView {
	NSString *_rid;
	UIView *_contentView;
	UILabel *_textLabel, *_detailTextLabel;
@public
	BOOL _grouped, _footer;
}
- (instancetype)initWithReuseIdentifier:(NSString *)rid
{
	self = [super initWithFrame:CGRectMake(0, 0, 320, 28)];
	if (self) {
		_rid = [rid copy];
		_contentView = [[UIView alloc] initWithFrame:[self bounds]];
		[_contentView setAutoresizingMask:NSViewWidthSizable | NSViewHeightSizable];
		[self addSubview:_contentView];
	}
	return self;
}
- (instancetype)initWithFrame:(CGRect)f { self = [self initWithReuseIdentifier:nil]; if (self) [self setFrame:f]; return self; }
- (NSString *)reuseIdentifier { return _rid; }
- (UIView *)contentView { return _contentView; }
- (UILabel *)textLabel
{
	if (_textLabel == nil) { _textLabel = [[UILabel alloc] initWithFrame:CGRectZero]; [_contentView addSubview:_textLabel]; [self setNeedsLayout]; }
	return _textLabel;
}
- (UILabel *)detailTextLabel { return _detailTextLabel; }
- (void)prepareForReuse {}
- (void)layoutSubviews
{
	NSRect b = [self bounds];
	if (_textLabel) {
		UIFont *f = _grouped ? [UIFont systemFontOfSize:13] : [UIFont boldSystemFontOfSize:15];
		if (![[_textLabel font] isEqual:f]) { [_textLabel setFont:f]; [_textLabel setTextColor:_grouped ? [UIColor secondaryLabelColor] : [UIColor blackColor]]; }
		CGFloat lh = MBLineHeight(f);
		CGFloat y = _grouped ? (_footer ? 6 : b.size.height - lh - 6) : floor((b.size.height - lh) / 2);
		[_textLabel setFrame:NSMakeRect(16, y, b.size.width - 32, lh)];
	}
}
@end

// =============================================================================================
@interface MBSectionInfo : NSObject {
@public
	NSInteger rows;
	CGFloat headerH, footerH, y;  // y: top of the header
	NSMutableData *heights;       // CGFloat per row
	NSMutableData *measured;      // BOOL per row (automatic heights)
	NSString *headerTitle, *footerTitle;
}
@end
@implementation MBSectionInfo
- (CGFloat *)h { return (CGFloat *)[heights mutableBytes]; }
- (BOOL *)m { return (BOOL *)[measured mutableBytes]; }
- (CGFloat)rowsHeight { CGFloat t = 0; CGFloat *h = [self h]; for (NSInteger i = 0; i < rows; i++) t += h[i]; return t; }
@end

@implementation UITableView {
	UITableViewStyle _style;
	__weak id<UITableViewDataSource> _dataSource;
	CGFloat _rowHeight, _sectionHeaderHeight, _sectionFooterHeight, _estRow, _estHeader, _estFooter, _headerTopPadding;
	UIEdgeInsets _separatorInset;
	UITableViewCellSeparatorStyle _sepStyle;
	UIColor *_sepColor;
	UIView *_backgroundView, *_tableHeaderView, *_tableFooterView;
	BOOL _allowsSelection, _multi, _selectDuringEdit, _multiDuringEdit, _editing, _readable;
	NSMutableDictionary *_registered;      // id -> Class or UINib
	NSMutableDictionary *_registeredHF;    // id -> Class
	NSMutableDictionary *_reuse;           // id -> NSMutableArray of cells
	NSMutableDictionary *_reuseHF;
	NSMutableDictionary *_visible;         // key -> cell
	NSMutableDictionary *_headerViews, *_footerViews; // section -> view
	NSMutableArray *_sections;
	NSMutableOrderedSet *_selected;        // keys
	BOOL _needsReload, _tiling;
	NSInteger _updateDepth;
	NSMutableArray *_pendingInserts, *_pendingDeletes;
	NSMutableIndexSet *_pendingInsertSections, *_pendingDeleteSections;
	NSNumber *_touchKey, *_swipeKey;
	UITableViewCell *_trackingCell;
	BOOL _swipeDecided, _swiping, _dismissedSwipe;
	NSPoint _touchStart;
}

- (instancetype)initWithFrame:(CGRect)frame style:(UITableViewStyle)style
{
	self = [super initWithFrame:frame];
	if (self) {
		_style = style;
		_rowHeight = UITableViewAutomaticDimension;
		_sectionHeaderHeight = UITableViewAutomaticDimension;
		_sectionFooterHeight = UITableViewAutomaticDimension;
		_estRow = 44;
		_separatorInset = UIEdgeInsetsMake(0, 16, 0, 0);
		_sepStyle = UITableViewCellSeparatorStyleSingleLine;
		_allowsSelection = YES;
		_registered = [NSMutableDictionary dictionary]; _registeredHF = [NSMutableDictionary dictionary];
		_reuse = [NSMutableDictionary dictionary]; _reuseHF = [NSMutableDictionary dictionary];
		_visible = [NSMutableDictionary dictionary];
		_headerViews = [NSMutableDictionary dictionary]; _footerViews = [NSMutableDictionary dictionary];
		_sections = [NSMutableArray array];
		_selected = [NSMutableOrderedSet orderedSet];
		_needsReload = YES;
		[self setAlwaysBounceVertical:YES];
		[self setBackgroundColor:style == UITableViewStylePlain ? [UIColor whiteColor] : [UIColor systemGroupedBackgroundColor]];
	}
	return self;
}
- (instancetype)initWithFrame:(CGRect)frame { return [self initWithFrame:frame style:UITableViewStylePlain]; }

// --- properties -------------------------------------------------------------------------------
- (UITableViewStyle)style { return _style; }
- (id<UITableViewDataSource>)dataSource { return _dataSource; }
- (void)setDataSource:(id<UITableViewDataSource>)d { _dataSource = d; [self macbox_markReload]; }
- (id<UITableViewDelegate>)delegate { return (id<UITableViewDelegate>)[super delegate]; }
- (void)setDelegate:(id<UITableViewDelegate>)d { [super setDelegate:d]; [self macbox_markReload]; }
- (CGFloat)rowHeight { return _rowHeight; }
- (void)setRowHeight:(CGFloat)h { _rowHeight = h; [self macbox_markReload]; }
- (CGFloat)sectionHeaderHeight { return _sectionHeaderHeight; }
- (void)setSectionHeaderHeight:(CGFloat)h { _sectionHeaderHeight = h; [self macbox_markReload]; }
- (CGFloat)sectionFooterHeight { return _sectionFooterHeight; }
- (void)setSectionFooterHeight:(CGFloat)h { _sectionFooterHeight = h; [self macbox_markReload]; }
- (CGFloat)estimatedRowHeight { return _estRow; }
- (void)setEstimatedRowHeight:(CGFloat)h { _estRow = h > 0 ? h : 44; }
- (CGFloat)estimatedSectionHeaderHeight { return _estHeader; }
- (void)setEstimatedSectionHeaderHeight:(CGFloat)h { _estHeader = h; }
- (CGFloat)estimatedSectionFooterHeight { return _estFooter; }
- (void)setEstimatedSectionFooterHeight:(CGFloat)h { _estFooter = h; }
- (UIEdgeInsets)separatorInset { return _separatorInset; }
- (void)setSeparatorInset:(UIEdgeInsets)i { _separatorInset = i; for (UIView *c in [_visible allValues]) [c setNeedsDisplay:YES]; }
- (UITableViewCellSeparatorStyle)separatorStyle { return _sepStyle; }
- (void)setSeparatorStyle:(UITableViewCellSeparatorStyle)s { _sepStyle = s; for (UIView *c in [_visible allValues]) [c setNeedsDisplay:YES]; }
- (UIColor *)separatorColor { return _sepColor; }
- (void)setSeparatorColor:(UIColor *)c { _sepColor = c; }
- (UIView *)backgroundView { return _backgroundView; }
- (void)setBackgroundView:(UIView *)v { [_backgroundView removeFromSuperview]; _backgroundView = v; if (v) [self insertSubview:v atIndex:0]; [self setNeedsLayout]; }
- (UIView *)tableHeaderView { return _tableHeaderView; }
- (void)setTableHeaderView:(UIView *)v { [_tableHeaderView removeFromSuperview]; _tableHeaderView = v; if (v) [self addSubview:v]; [self macbox_markReload]; }
- (UIView *)tableFooterView { return _tableFooterView; }
- (void)setTableFooterView:(UIView *)v { [_tableFooterView removeFromSuperview]; _tableFooterView = v; if (v) [self addSubview:v]; [self macbox_markReload]; }
- (BOOL)allowsSelection { return _allowsSelection; }
- (void)setAllowsSelection:(BOOL)v { _allowsSelection = v; }
- (BOOL)allowsMultipleSelection { return _multi; }
- (void)setAllowsMultipleSelection:(BOOL)v { _multi = v; }
- (BOOL)allowsSelectionDuringEditing { return _selectDuringEdit; }
- (void)setAllowsSelectionDuringEditing:(BOOL)v { _selectDuringEdit = v; }
- (BOOL)allowsMultipleSelectionDuringEditing { return _multiDuringEdit; }
- (void)setAllowsMultipleSelectionDuringEditing:(BOOL)v { _multiDuringEdit = v; }
- (CGFloat)sectionHeaderTopPadding { return _headerTopPadding; }
- (void)setSectionHeaderTopPadding:(CGFloat)p { _headerTopPadding = p; }
- (BOOL)cellLayoutMarginsFollowReadableWidth { return _readable; }
- (void)setCellLayoutMarginsFollowReadableWidth:(BOOL)v { _readable = v; }
- (BOOL)isEditing { return _editing; }
- (void)setEditing:(BOOL)e { [self setEditing:e animated:NO]; }
- (void)setEditing:(BOOL)e animated:(BOOL)a
{
	if (_editing == e) return;
	_editing = e;
	_swipeKey = nil;
	if (MBTT()) fprintf(stderr, "[uikit-table] editing %d\n", e);
	for (UITableViewCell *c in [_visible allValues]) { [c macbox_hideActions]; [c setEditing:e animated:a]; [c setNeedsLayout]; }
	if (e) { for (NSNumber *k in [_selected copy]) [self deselectRowAtIndexPath:MBPath(k) animated:NO]; }
	[self setNeedsLayout];
	MacboxUIKitScheduleUpdate();
}

- (void)macbox_markReload { _needsReload = YES; [self setNeedsLayout]; }

// --- data -------------------------------------------------------------------------------------
- (NSInteger)macbox_numberOfSectionsFromSource
{
	id ds = _dataSource;
	if (ds == nil) return 0;
	return [ds respondsToSelector:@selector(numberOfSectionsInTableView:)] ? [ds numberOfSectionsInTableView:self] : 1;
}
- (CGFloat)macbox_defaultHeader:(BOOL)footer title:(NSString *)title section:(NSInteger)s
{
	if (_style == UITableViewStylePlain) return [title length] ? 28 : 0;
	if (footer) return [title length] ? 38 : 16;
	return [title length] ? 44 : (s == 0 ? 35 : 18);
}
// Re-reads counts, titles and heights from the data source and delegate.
- (void)macbox_rebuild
{
	id ds = _dataSource;
	id<UITableViewDelegate> dg = [self delegate];
	NSInteger ns = [self macbox_numberOfSectionsFromSource];
	NSMutableArray *old = _sections;
	_sections = [NSMutableArray array];
	for (NSInteger s = 0; s < ns; s++) {
		MBSectionInfo *si = [MBSectionInfo new];
		si->rows = MAX(0, [ds tableView:self numberOfRowsInSection:s]);
		si->headerTitle = [ds respondsToSelector:@selector(tableView:titleForHeaderInSection:)] ? [ds tableView:self titleForHeaderInSection:s] : nil;
		si->footerTitle = [ds respondsToSelector:@selector(tableView:titleForFooterInSection:)] ? [ds tableView:self titleForFooterInSection:s] : nil;
		CGFloat hh = [dg respondsToSelector:@selector(tableView:heightForHeaderInSection:)] ? [dg tableView:self heightForHeaderInSection:s] : _sectionHeaderHeight;
		if (hh < 0) hh = [dg respondsToSelector:@selector(tableView:viewForHeaderInSection:)] && [dg tableView:self viewForHeaderInSection:s] ? 28 : [self macbox_defaultHeader:NO title:si->headerTitle section:s];
		CGFloat fh = [dg respondsToSelector:@selector(tableView:heightForFooterInSection:)] ? [dg tableView:self heightForFooterInSection:s] : _sectionFooterHeight;
		if (fh < 0) fh = [self macbox_defaultHeader:YES title:si->footerTitle section:s];
		si->headerH = hh; si->footerH = fh;
		si->heights = [NSMutableData dataWithLength:sizeof(CGFloat) * MAX(1, si->rows)];
		si->measured = [NSMutableData dataWithLength:MAX(1, si->rows)];
		CGFloat *h = [si h]; BOOL *m = [si m];
		MBSectionInfo *prev = s < (NSInteger)[old count] ? old[s] : nil;
		for (NSInteger r = 0; r < si->rows; r++) {
			CGFloat rh = [dg respondsToSelector:@selector(tableView:heightForRowAtIndexPath:)] ? [dg tableView:self heightForRowAtIndexPath:[NSIndexPath indexPathForRow:r inSection:s]] : _rowHeight;
			if (rh >= 0) { h[r] = rh; m[r] = YES; }
			else if (prev && r < prev->rows && [prev m][r] && prev->rows == si->rows) { h[r] = [prev h][r]; m[r] = YES; }
			else {
				CGFloat est = [dg respondsToSelector:@selector(tableView:estimatedHeightForRowAtIndexPath:)] ? [dg tableView:self estimatedHeightForRowAtIndexPath:[NSIndexPath indexPathForRow:r inSection:s]] : _estRow;
				h[r] = est > 0 ? est : 44; m[r] = NO;
			}
		}
		[_sections addObject:si];
	}
	[self macbox_computeOffsets];
}
- (void)macbox_computeOffsets
{
	CGFloat y = _tableHeaderView ? [_tableHeaderView frame].size.height : 0;
	for (MBSectionInfo *si in _sections) { si->y = y; y += si->headerH + [si rowsHeight] + si->footerH; }
	if (_tableFooterView) y += [_tableFooterView frame].size.height;
	[self setContentSize:CGSizeMake([self bounds].size.width, y)];
}
- (void)macbox_ensureBuilt { if (_needsReload) [self macbox_reloadNow]; }
- (void)macbox_reloadNow
{
	_needsReload = NO;
	if (MBTT()) fprintf(stderr, "[uikit-table] reload\n");
	for (NSNumber *k in [_visible allKeys]) [self macbox_enqueue:k];
	[self macbox_rebuild];
	[_selected removeAllObjects];
	_swipeKey = nil;
	[self macbox_tile];
}

// --- geometry ---------------------------------------------------------------------------------
- (NSInteger)numberOfSections { [self macbox_ensureBuilt]; return [_sections count]; }
- (NSInteger)numberOfRowsInSection:(NSInteger)s { [self macbox_ensureBuilt]; return s >= 0 && s < (NSInteger)[_sections count] ? ((MBSectionInfo *)_sections[s])->rows : 0; }
- (CGFloat)macbox_rowY:(NSInteger)r section:(MBSectionInfo *)si { CGFloat y = si->y + si->headerH; CGFloat *h = [si h]; for (NSInteger i = 0; i < r; i++) y += h[i]; return y; }
- (CGFloat)macbox_inset { return _style == UITableViewStyleInsetGrouped ? 20 : 0; }
- (CGRect)rectForRowAtIndexPath:(NSIndexPath *)p
{
	[self macbox_ensureBuilt];
	NSInteger s = [p section], r = [p row];
	if (s < 0 || s >= (NSInteger)[_sections count]) return CGRectZero;
	MBSectionInfo *si = _sections[s];
	if (r < 0 || r >= si->rows) return CGRectZero;
	CGFloat in = [self macbox_inset];
	return CGRectMake(in, [self macbox_rowY:r section:si], [self bounds].size.width - 2 * in, [si h][r]);
}
- (CGRect)rectForSection:(NSInteger)s
{
	[self macbox_ensureBuilt];
	if (s < 0 || s >= (NSInteger)[_sections count]) return CGRectZero;
	MBSectionInfo *si = _sections[s];
	return CGRectMake(0, si->y, [self bounds].size.width, si->headerH + [si rowsHeight] + si->footerH);
}
- (CGRect)rectForHeaderInSection:(NSInteger)s
{
	[self macbox_ensureBuilt];
	if (s < 0 || s >= (NSInteger)[_sections count]) return CGRectZero;
	MBSectionInfo *si = _sections[s];
	return CGRectMake(0, si->y, [self bounds].size.width, si->headerH);
}
- (CGRect)rectForFooterInSection:(NSInteger)s
{
	[self macbox_ensureBuilt];
	if (s < 0 || s >= (NSInteger)[_sections count]) return CGRectZero;
	MBSectionInfo *si = _sections[s];
	return CGRectMake(0, si->y + si->headerH + [si rowsHeight], [self bounds].size.width, si->footerH);
}
- (NSIndexPath *)indexPathForRowAtPoint:(CGPoint)p
{
	[self macbox_ensureBuilt];
	for (NSInteger s = 0; s < (NSInteger)[_sections count]; s++) {
		MBSectionInfo *si = _sections[s];
		CGFloat y = si->y + si->headerH;
		if (p.y < y) return nil;
		CGFloat *h = [si h];
		for (NSInteger r = 0; r < si->rows; r++) { if (p.y < y + h[r]) return [NSIndexPath indexPathForRow:r inSection:s]; y += h[r]; }
	}
	return nil;
}
- (NSArray *)indexPathsForRowsInRect:(CGRect)rect
{
	[self macbox_ensureBuilt];
	NSMutableArray *a = [NSMutableArray array];
	for (NSInteger s = 0; s < (NSInteger)[_sections count]; s++) {
		MBSectionInfo *si = _sections[s];
		CGFloat y = si->y + si->headerH; CGFloat *h = [si h];
		for (NSInteger r = 0; r < si->rows; r++) {
			if (y + h[r] > CGRectGetMinY(rect) && y < CGRectGetMaxY(rect)) [a addObject:[NSIndexPath indexPathForRow:r inSection:s]];
			y += h[r];
		}
	}
	return a;
}
- (NSIndexPath *)indexPathForCell:(UITableViewCell *)cell
{
	for (NSNumber *k in _visible) if (_visible[k] == cell) return MBPath(k);
	return nil;
}
- (UITableViewCell *)cellForRowAtIndexPath:(NSIndexPath *)p { [self macbox_ensureBuilt]; return _visible[MBKeyOf(p)]; }
- (NSArray *)visibleCells
{
	NSArray *keys = [[_visible allKeys] sortedArrayUsingSelector:@selector(compare:)];
	NSMutableArray *a = [NSMutableArray array];
	for (NSNumber *k in keys) [a addObject:_visible[k]];
	return a;
}
- (NSArray *)indexPathsForVisibleRows
{
	NSMutableArray *a = [NSMutableArray array];
	for (NSNumber *k in [[_visible allKeys] sortedArrayUsingSelector:@selector(compare:)]) [a addObject:MBPath(k)];
	return a;
}
- (UIView *)headerViewForSection:(NSInteger)s { return _headerViews[@(s)]; }
- (UIView *)footerViewForSection:(NSInteger)s { return _footerViews[@(s)]; }

// --- reuse ------------------------------------------------------------------------------------
- (void)registerClass:(Class)cls forCellReuseIdentifier:(NSString *)rid { if (cls) _registered[rid] = cls; else [_registered removeObjectForKey:rid]; }
- (void)registerNib:(id)nib forCellReuseIdentifier:(NSString *)rid { if (nib) _registered[rid] = nib; else [_registered removeObjectForKey:rid]; }
- (void)registerClass:(Class)cls forHeaderFooterViewReuseIdentifier:(NSString *)rid { if (cls) _registeredHF[rid] = cls; }
- (UITableViewCell *)dequeueReusableCellWithIdentifier:(NSString *)rid
{
	NSMutableArray *pool = _reuse[rid];
	UITableViewCell *cell = [pool lastObject];
	if (cell) { [pool removeLastObject]; [cell prepareForReuse]; if (MBTT()) fprintf(stderr, "[uikit-table] dequeue %s reused\n", [rid UTF8String]); return cell; }
	id reg = _registered[rid];
	if (reg == nil) return nil;
	if ([reg isKindOfClass:[UINib class]]) {
		for (id o in [(UINib *)reg instantiateWithOwner:nil options:nil]) if ([o isKindOfClass:[UITableViewCell class]]) { cell = o; break; }
	} else cell = [[(Class)reg alloc] initWithStyle:UITableViewCellStyleDefault reuseIdentifier:rid];
	[cell macbox_setReuseIdentifier:rid];
	if (MBTT()) fprintf(stderr, "[uikit-table] dequeue %s new %s\n", [rid UTF8String], object_getClassName(cell));
	return cell;
}
- (UITableViewCell *)dequeueReusableCellWithIdentifier:(NSString *)rid forIndexPath:(NSIndexPath *)p
{
	UITableViewCell *c = [self dequeueReusableCellWithIdentifier:rid];
	if (c == nil) [NSException raise:NSInternalInconsistencyException format:@"unable to dequeue a cell with identifier %@ - must register a nib or a class for the identifier", rid];
	CGRect r = [self rectForRowAtIndexPath:p];
	if (r.size.width > 0) [c setFrame:r];
	return c;
}
- (UIView *)dequeueReusableHeaderFooterViewWithIdentifier:(NSString *)rid
{
	NSMutableArray *pool = _reuseHF[rid];
	UIView *v = [pool lastObject];
	if (v) { [pool removeLastObject]; return v; }
	Class cls = _registeredHF[rid];
	if (cls == nil) return nil;
	return [cls instancesRespondToSelector:@selector(initWithReuseIdentifier:)] ? [[cls alloc] initWithReuseIdentifier:rid] : [[cls alloc] initWithFrame:CGRectZero];
}
- (void)macbox_enqueue:(NSNumber *)key
{
	UITableViewCell *c = _visible[key];
	if (c == nil) return;
	[_visible removeObjectForKey:key];
	id<UITableViewDelegate> dg = [self delegate];
	if ([dg respondsToSelector:@selector(tableView:didEndDisplayingCell:forRowAtIndexPath:)]) [dg tableView:self didEndDisplayingCell:c forRowAtIndexPath:MBPath(key)];
	if (c == _trackingCell && [self isTracking]) { [c setHidden:YES]; return; } // keep the touched view in the responder chain
	[c removeFromSuperview];
	NSString *rid = [c reuseIdentifier];
	if (rid) { NSMutableArray *pool = _reuse[rid]; if (!pool) _reuse[rid] = pool = [NSMutableArray array]; if ([pool count] < 32) [pool addObject:c]; }
}

// --- tiling -----------------------------------------------------------------------------------
- (UITableViewCell *)macbox_cellFor:(NSIndexPath *)p
{
	id ds = _dataSource;
	UITableViewCell *c = [ds tableView:self cellForRowAtIndexPath:p];
	if (c == nil) {
		fprintf(stderr, "[macbox-uikit] UITableView dataSource returned a nil cell for row %ld section %ld\n", (long)[p row], (long)[p section]);
		c = [[UITableViewCell alloc] initWithStyle:UITableViewCellStyleDefault reuseIdentifier:nil];
	}
	c->_table = self;
	[c setHidden:NO];
	if ([c isEditing] != _editing) [c setEditing:_editing animated:NO];
	return c;
}

- (void)macbox_tile
{
	if (_tiling) return;
	_tiling = YES;
	CGFloat W = [self bounds].size.width, in = [self macbox_inset];
	if (_tableHeaderView) { NSRect f = [_tableHeaderView frame]; [_tableHeaderView setFrame:NSMakeRect(0, 0, W, f.size.height)]; }
	if (_tableFooterView) {
		CGFloat y = 0; for (MBSectionInfo *si in _sections) y = si->y + si->headerH + [si rowsHeight] + si->footerH;
		if ([_sections count] == 0) y = _tableHeaderView ? [_tableHeaderView frame].size.height : 0;
		NSRect f = [_tableFooterView frame]; [_tableFooterView setFrame:NSMakeRect(0, y, W, f.size.height)];
	}
	[_backgroundView setFrame:[self bounds]];
	for (int pass = 0; pass < 4; pass++) {
		NSRect vis = [self bounds];
		BOOL remeasured = NO;
		NSMutableSet *needed = [NSMutableSet set];
		for (NSInteger s = 0; s < (NSInteger)[_sections count] && !remeasured; s++) {
			MBSectionInfo *si = _sections[s];
			CGFloat y = si->y + si->headerH; CGFloat *h = [si h]; BOOL *m = [si m];
			for (NSInteger r = 0; r < si->rows; r++) {
				if (y + h[r] > NSMinY(vis) && y < NSMaxY(vis)) {
					NSNumber *k = MBKey(s, r);
					[needed addObject:k];
					UITableViewCell *c = _visible[k];
					BOOL isNew = c == nil;
					NSIndexPath *p = [NSIndexPath indexPathForRow:r inSection:s];
					if (isNew) c = [self macbox_cellFor:p];
					if (!m[r]) { // automatic height: measure now
						CGFloat mh = [c macbox_fittingHeightForWidth:W - 2 * in];
						m[r] = YES;
						if (fabs(mh - h[r]) > 0.5) {
							h[r] = mh;
							if (isNew) { [c removeFromSuperview]; NSString *rid = [c reuseIdentifier]; if (rid) { NSMutableArray *pool = _reuse[rid]; if (!pool) _reuse[rid] = pool = [NSMutableArray array]; [pool addObject:c]; } }
							[self macbox_computeOffsets];
							remeasured = YES;
							break;
						}
					}
					c->_hideSeparator = (r == si->rows - 1 && _style != UITableViewStylePlain);
					[c setFrame:NSMakeRect(in, y, W - 2 * in, h[r])];
					if (isNew) {
						_visible[k] = c;
						if ([c superview] != self) [self insertSubview:c atIndex:_backgroundView ? 1 : 0];
						[c setSelected:[_selected containsObject:k] animated:NO];
						id<UITableViewDelegate> dg = [self delegate];
						if ([dg respondsToSelector:@selector(tableView:willDisplayCell:forRowAtIndexPath:)]) [dg tableView:self willDisplayCell:c forRowAtIndexPath:p];
					}
					[c setNeedsLayout];
				}
				y += h[r];
			}
		}
		if (remeasured) continue;
		for (NSNumber *k in [[_visible allKeys] copy]) if (![needed containsObject:k]) [self macbox_enqueue:k];
		break;
	}
	[self macbox_tileHeaders];
	_tiling = NO;
	[self setNeedsDisplay:YES];
}

- (UIView *)macbox_headerFooter:(BOOL)footer section:(NSInteger)s info:(MBSectionInfo *)si
{
	id<UITableViewDelegate> dg = [self delegate];
	UIView *v = nil;
	SEL sel = footer ? @selector(tableView:viewForFooterInSection:) : @selector(tableView:viewForHeaderInSection:);
	if ([dg respondsToSelector:sel]) v = ((UIView *(*)(id, SEL, id, NSInteger))objc_msgSend)(dg, sel, self, s);
	NSString *title = footer ? si->footerTitle : si->headerTitle;
	if (v == nil && [title length]) {
		UITableViewHeaderFooterView *hf = [[UITableViewHeaderFooterView alloc] initWithReuseIdentifier:nil];
		hf->_grouped = _style != UITableViewStylePlain;
		hf->_footer = footer;
		[[hf textLabel] setText:hf->_grouped && !footer ? [title uppercaseString] : title];
		if (!hf->_grouped) [hf setBackgroundColor:[UIColor colorWithWhite:0.96 alpha:1]];
		v = hf;
	}
	return v;
}
- (void)macbox_tileHeaders
{
	NSRect vis = [self bounds];
	CGFloat W = vis.size.width;
	for (int f = 0; f < 2; f++) {
		NSMutableDictionary *dict = f ? _footerViews : _headerViews;
		NSMutableSet *keep = [NSMutableSet set];
		for (NSInteger s = 0; s < (NSInteger)[_sections count]; s++) {
			MBSectionInfo *si = _sections[s];
			CGFloat y = f ? si->y + si->headerH + [si rowsHeight] : si->y, h = f ? si->footerH : si->headerH;
			if (h <= 0 || y + h <= NSMinY(vis) || y >= NSMaxY(vis)) continue;
			UIView *v = dict[@(s)];
			if (v == nil) { v = [self macbox_headerFooter:f section:s info:si]; if (v == nil) continue; dict[@(s)] = v; [self addSubview:v]; }
			[v setFrame:NSMakeRect(0, y, W, h)];
			[keep addObject:@(s)];
		}
		for (NSNumber *k in [[dict allKeys] copy]) if (![keep containsObject:k]) { [dict[k] removeFromSuperview]; [dict removeObjectForKey:k]; }
	}
}

- (void)layoutSubviews
{
	if (_needsReload) [self macbox_reloadNow];
	else {
		// width changes re-measure automatic rows
		[self macbox_computeOffsets];
		[self macbox_tile];
	}
}
- (void)setContentOffset:(CGPoint)o
{
	[super setContentOffset:o];
	if (!_needsReload) [self macbox_tile];
}
- (void)setFrameSize:(NSSize)s
{
	BOOL widthChanged = s.width != [self frame].size.width;
	[super setFrameSize:s];
	if (widthChanged) for (MBSectionInfo *si in _sections) { BOOL *m = [si m]; if (_rowHeight < 0) for (NSInteger r = 0; r < si->rows; r++) m[r] = NO; }
	[self setNeedsLayout];
}

- (void)reloadData
{
	if (MBTT()) fprintf(stderr, "[uikit-table] reloadData\n");
	_needsReload = YES;
	[self macbox_reloadNow];
	MacboxUIKitScheduleUpdate();
}
- (void)reloadRowsAtIndexPaths:(NSArray *)paths withRowAnimation:(UITableViewRowAnimation)a
{
	[self macbox_ensureBuilt];
	id<UITableViewDelegate> dg = [self delegate];
	for (NSIndexPath *p in paths) {
		NSNumber *k = MBKeyOf(p);
		if ([p section] < (NSInteger)[_sections count]) {
			MBSectionInfo *si = _sections[[p section]];
			if ([p row] < si->rows) {
				CGFloat rh = [dg respondsToSelector:@selector(tableView:heightForRowAtIndexPath:)] ? [dg tableView:self heightForRowAtIndexPath:p] : _rowHeight;
				if (rh >= 0) [si h][[p row]] = rh; else [si m][[p row]] = NO;
			}
		}
		if (_visible[k]) [self macbox_enqueue:k];
	}
	[self macbox_computeOffsets];
	[self macbox_tile];
	MacboxUIKitScheduleUpdate();
}
- (void)reloadSections:(NSIndexSet *)sections withRowAnimation:(UITableViewRowAnimation)a { [self reloadData]; }

// --- batch updates ----------------------------------------------------------------------------
- (void)beginUpdates
{
	if (_updateDepth++ == 0) {
		[self macbox_ensureBuilt];
		_pendingInserts = [NSMutableArray array]; _pendingDeletes = [NSMutableArray array];
		_pendingInsertSections = [NSMutableIndexSet indexSet]; _pendingDeleteSections = [NSMutableIndexSet indexSet];
	}
}
- (void)endUpdates
{
	if (_updateDepth == 0) return;
	if (--_updateDepth > 0) return;
	[self macbox_applyUpdates];
}
- (void)performBatchUpdates:(void (^)(void))updates completion:(void (^)(BOOL))completion
{
	[self beginUpdates];
	if (updates) updates();
	[self endUpdates];
	if (completion) { void (^c)(BOOL) = [completion copy]; MacboxUIKitRunSoon(^{ c(YES); }); }
}
- (void)insertRowsAtIndexPaths:(NSArray *)paths withRowAnimation:(UITableViewRowAnimation)a { [self beginUpdates]; [_pendingInserts addObjectsFromArray:paths]; [self endUpdates]; }
- (void)deleteRowsAtIndexPaths:(NSArray *)paths withRowAnimation:(UITableViewRowAnimation)a { [self beginUpdates]; [_pendingDeletes addObjectsFromArray:paths]; [self endUpdates]; }
- (void)insertSections:(NSIndexSet *)s withRowAnimation:(UITableViewRowAnimation)a { [self beginUpdates]; [_pendingInsertSections addIndexes:s]; [self endUpdates]; }
- (void)deleteSections:(NSIndexSet *)s withRowAnimation:(UITableViewRowAnimation)a { [self beginUpdates]; [_pendingDeleteSections addIndexes:s]; [self endUpdates]; }
- (void)moveRowAtIndexPath:(NSIndexPath *)from toIndexPath:(NSIndexPath *)to
{
	[self beginUpdates]; [_pendingDeletes addObject:from]; [_pendingInserts addObject:to]; [self endUpdates];
}

- (void)macbox_applyUpdates
{
	NSInteger oldSections = [_sections count];
	NSMutableArray *oldRows = [NSMutableArray array];
	for (MBSectionInfo *si in _sections) [oldRows addObject:@(si->rows)];
	if (MBTT()) fprintf(stderr, "[uikit-table] update: %lu inserted, %lu deleted rows\n", (unsigned long)[_pendingInserts count], (unsigned long)[_pendingDeletes count]);
	NSInteger newSections = [self macbox_numberOfSectionsFromSource];
	NSInteger expectSections = oldSections + (NSInteger)[_pendingInsertSections count] - (NSInteger)[_pendingDeleteSections count];
	if (newSections != expectSections)
		[NSException raise:NSInternalInconsistencyException format:@"Invalid update: invalid number of sections. The number of sections contained in the table view after the update (%ld) must be equal to the number of sections contained in the table view before the update (%ld), plus or minus the number of sections inserted or deleted (%lu inserted, %lu deleted).",
			(long)newSections, (long)oldSections, (unsigned long)[_pendingInsertSections count], (unsigned long)[_pendingDeleteSections count]];
	if ([_pendingInsertSections count] == 0 && [_pendingDeleteSections count] == 0) {
		for (NSInteger s = 0; s < newSections; s++) {
			NSInteger before = [oldRows[s] integerValue], ins = 0, del = 0;
			for (NSIndexPath *p in _pendingInserts) if ([p section] == s) ins++;
			for (NSIndexPath *p in _pendingDeletes) if ([p section] == s) del++;
			NSInteger after = MAX(0, [_dataSource tableView:self numberOfRowsInSection:s]);
			if (after != before + ins - del)
				[NSException raise:NSInternalInconsistencyException format:@"Invalid update: invalid number of rows in section %ld. The number of rows contained in an existing section after the update (%ld) must be equal to the number of rows contained in that section before the update (%ld), plus or minus the number of rows inserted or deleted from that section (%ld inserted, %ld deleted).",
					(long)s, (long)after, (long)before, (long)ins, (long)del];
		}
	}
	// remap the selection: deleted rows drop out, rows after deletions move up, after insertions down
	NSMutableOrderedSet *sel = [NSMutableOrderedSet orderedSet];
	for (NSNumber *k in _selected) {
		NSIndexPath *p = MBPath(k);
		BOOL gone = NO; NSInteger row = [p row];
		for (NSIndexPath *d in _pendingDeletes) { if ([d section] != [p section]) continue; if ([d row] == [p row]) gone = YES; else if ([d row] < [p row]) row--; }
		if (gone || [_pendingDeleteSections containsIndex:[p section]]) continue;
		for (NSIndexPath *i in [_pendingInserts sortedArrayUsingSelector:@selector(compare:)]) if ([i section] == [p section] && [i row] <= row) row++;
		[sel addObject:MBKey([p section], row)];
	}
	_selected = sel;
	_swipeKey = nil;
	for (NSNumber *k in [_visible allKeys]) [self macbox_enqueue:k];
	[self macbox_rebuild];
	CGPoint o = [self contentOffset], m = CGPointMake(0, fmax(0, [self contentSize].height - [self bounds].size.height));
	if (o.y > m.y) [super setContentOffset:m];
	[self macbox_tile];
	_pendingInserts = _pendingDeletes = nil;
	MacboxUIKitScheduleUpdate();
}

// --- selection --------------------------------------------------------------------------------
- (NSIndexPath *)indexPathForSelectedRow { NSNumber *k = [_selected firstObject]; return k ? MBPath(k) : nil; }
- (NSArray *)indexPathsForSelectedRows
{
	if ([_selected count] == 0) return nil;
	NSMutableArray *a = [NSMutableArray array];
	for (NSNumber *k in _selected) [a addObject:MBPath(k)];
	return a;
}
- (void)selectRowAtIndexPath:(NSIndexPath *)p animated:(BOOL)a scrollPosition:(UITableViewScrollPosition)pos
{
	if (p == nil) { for (NSNumber *k in [_selected copy]) [self deselectRowAtIndexPath:MBPath(k) animated:a]; return; }
	[self macbox_ensureBuilt];
	if (!(_editing ? _multiDuringEdit : _multi)) for (NSNumber *k in [_selected copy]) if (![k isEqual:MBKeyOf(p)]) [self deselectRowAtIndexPath:MBPath(k) animated:a];
	[_selected addObject:MBKeyOf(p)];
	[_visible[MBKeyOf(p)] setSelected:YES animated:a];
	if (pos != UITableViewScrollPositionNone) [self scrollToRowAtIndexPath:p atScrollPosition:pos animated:a];
}
- (void)deselectRowAtIndexPath:(NSIndexPath *)p animated:(BOOL)a
{
	if (p == nil) return;
	[_selected removeObject:MBKeyOf(p)];
	[_visible[MBKeyOf(p)] setSelected:NO animated:a];
}
- (void)macbox_userSelect:(NSIndexPath *)p
{
	id<UITableViewDelegate> dg = [self delegate];
	BOOL multi = _editing ? _multiDuringEdit : _multi;
	if (multi && [_selected containsObject:MBKeyOf(p)]) {
		NSIndexPath *d = p;
		if ([dg respondsToSelector:@selector(tableView:willDeselectRowAtIndexPath:)]) d = [dg tableView:self willDeselectRowAtIndexPath:p];
		if (d == nil) return;
		[self deselectRowAtIndexPath:d animated:NO];
		if ([dg respondsToSelector:@selector(tableView:didDeselectRowAtIndexPath:)]) [dg tableView:self didDeselectRowAtIndexPath:d];
		return;
	}
	if ([dg respondsToSelector:@selector(tableView:willSelectRowAtIndexPath:)]) { p = [dg tableView:self willSelectRowAtIndexPath:p]; if (p == nil) return; }
	if (!multi) for (NSNumber *k in [_selected copy]) {
		if ([k isEqual:MBKeyOf(p)]) continue;
		NSIndexPath *d = MBPath(k);
		if ([dg respondsToSelector:@selector(tableView:willDeselectRowAtIndexPath:)]) d = [dg tableView:self willDeselectRowAtIndexPath:d];
		if (d == nil) continue;
		[self deselectRowAtIndexPath:d animated:NO];
		if ([dg respondsToSelector:@selector(tableView:didDeselectRowAtIndexPath:)]) [dg tableView:self didDeselectRowAtIndexPath:d];
	}
	[_selected addObject:MBKeyOf(p)];
	[_visible[MBKeyOf(p)] setSelected:YES animated:NO];
	if (MBTT()) fprintf(stderr, "[uikit-table] select row %ld section %ld\n", (long)[p row], (long)[p section]);
	if ([dg respondsToSelector:@selector(tableView:didSelectRowAtIndexPath:)]) [dg tableView:self didSelectRowAtIndexPath:p];
	MacboxUIKitScheduleUpdate();
}

- (void)scrollToRowAtIndexPath:(NSIndexPath *)p atScrollPosition:(UITableViewScrollPosition)pos animated:(BOOL)a
{
	CGRect r = [self rectForRowAtIndexPath:p];
	if (CGRectIsEmpty(r)) return;
	CGFloat H = [self bounds].size.height, y;
	switch (pos) {
	case UITableViewScrollPositionTop: y = r.origin.y; break;
	case UITableViewScrollPositionMiddle: y = CGRectGetMidY(r) - H / 2; break;
	case UITableViewScrollPositionBottom: y = CGRectGetMaxY(r) - H; break;
	default: [self scrollRectToVisible:r animated:a]; return;
	}
	y = fmax(0, fmin(y, fmax(0, [self contentSize].height - H)));
	[self setContentOffset:CGPointMake(0, y) animated:a];
}

// --- editing / swipe actions ------------------------------------------------------------------
- (UITableViewCellEditingStyle)macbox_editingStyleFor:(NSIndexPath *)p
{
	id ds = _dataSource;
	id<UITableViewDelegate> dg = [self delegate];
	if ([ds respondsToSelector:@selector(tableView:canEditRowAtIndexPath:)] && ![ds tableView:self canEditRowAtIndexPath:p]) return UITableViewCellEditingStyleNone;
	if ([dg respondsToSelector:@selector(tableView:editingStyleForRowAtIndexPath:)]) return [dg tableView:self editingStyleForRowAtIndexPath:p];
	return [ds respondsToSelector:@selector(tableView:commitEditingStyle:forRowAtIndexPath:)] ? UITableViewCellEditingStyleDelete : UITableViewCellEditingStyleNone;
}
- (void)macbox_hideSwipe
{
	if (_swipeKey == nil) return;
	UITableViewCell *c = _visible[_swipeKey];
	[c macbox_hideActions];
	id<UITableViewDelegate> dg = [self delegate];
	if (!_editing && [dg respondsToSelector:@selector(tableView:didEndEditingRowAtIndexPath:)]) [dg tableView:self didEndEditingRowAtIndexPath:MBPath(_swipeKey)];
	_swipeKey = nil;
}
// Reveal the trailing actions of a row (swipe or the editing-mode delete control).
- (BOOL)macbox_revealActionsFor:(NSIndexPath *)p
{
	id<UITableViewDelegate> dg = [self delegate];
	NSMutableArray *controls = [NSMutableArray array];
	UISwipeActionsConfiguration *cfg = [dg respondsToSelector:@selector(tableView:trailingSwipeActionsConfigurationForRowAtIndexPath:)] ? [dg tableView:self trailingSwipeActionsConfigurationForRowAtIndexPath:p] : nil;
	if (cfg) {
		for (UIContextualAction *a in [cfg actions]) {
			MBRowControl *b = [[MBRowControl alloc] initWithFrame:CGRectZero];
			b.kind = 1; b.title = [a title]; b.color = [a backgroundColor]; b.payload = a;
			[b addTarget:self action:@selector(macbox_actionTapped:) forControlEvents:UIControlEventTouchUpInside];
			[controls addObject:b];
		}
	} else if ([self macbox_editingStyleFor:p] == UITableViewCellEditingStyleDelete) {
		NSString *t = [dg respondsToSelector:@selector(tableView:titleForDeleteConfirmationButtonForRowAtIndexPath:)] ? [dg tableView:self titleForDeleteConfirmationButtonForRowAtIndexPath:p] : nil;
		MBRowControl *b = [[MBRowControl alloc] initWithFrame:CGRectZero];
		b.kind = 1; b.title = t ?: @"Delete"; b.color = [UIColor systemRedColor];
		[b addTarget:self action:@selector(macbox_actionTapped:) forControlEvents:UIControlEventTouchUpInside];
		[controls addObject:b];
	}
	if ([controls count] == 0) return NO;
	[self macbox_hideSwipe];
	UITableViewCell *c = _visible[MBKeyOf(p)];
	if (!_editing && [dg respondsToSelector:@selector(tableView:willBeginEditingRowAtIndexPath:)]) [dg tableView:self willBeginEditingRowAtIndexPath:p];
	_swipeKey = MBKeyOf(p);
	[c macbox_showActions:controls];
	if (MBTT()) fprintf(stderr, "[uikit-table] reveal %lu action(s) on row %ld\n", (unsigned long)[controls count], (long)[p row]);
	MacboxUIKitScheduleUpdate();
	return YES;
}
- (void)macbox_editControlTapped:(MBRowControl *)ctl
{
	for (NSNumber *k in _visible) if ([ctl isDescendantOf:_visible[k]]) {
		if ([_swipeKey isEqual:k]) [self macbox_hideSwipe]; else [self macbox_revealActionsFor:MBPath(k)];
		return;
	}
}
- (void)macbox_actionTapped:(MBRowControl *)b
{
	NSNumber *key = _swipeKey;
	if (key == nil) return;
	NSIndexPath *p = MBPath(key);
	UIContextualAction *a = b.payload;
	if (MBTT()) fprintf(stderr, "[uikit-table] action \"%s\" row %ld\n", [b.title UTF8String], (long)[p row]);
	if (a) {
		__weak UITableView *weakSelf = self;
		void (^done)(BOOL) = ^(BOOL performed) { [weakSelf macbox_hideSwipe]; };
		[self macbox_hideSwipe];
		[a handler](a, b, done);
	} else {
		[self macbox_hideSwipe];
		id ds = _dataSource;
		if ([ds respondsToSelector:@selector(tableView:commitEditingStyle:forRowAtIndexPath:)])
			[ds tableView:self commitEditingStyle:UITableViewCellEditingStyleDelete forRowAtIndexPath:p];
	}
	MacboxUIKitScheduleUpdate();
}

// --- touches ----------------------------------------------------------------------------------
- (void)touchesBegan:(NSSet *)touches withEvent:(UIEvent *)event
{
	[self macbox_ensureBuilt];
	[super touchesBegan:touches withEvent:event];
	UITouch *t = [touches anyObject];
	CGPoint p = [t locationInView:self];
	_touchStart = [t locationInView:nil];
	_swipeDecided = _swiping = NO;
	_dismissedSwipe = NO;
	_touchKey = nil;
	_trackingCell = nil;
	NSIndexPath *ip = [self indexPathForRowAtPoint:p];
	if (ip) _trackingCell = _visible[MBKeyOf(ip)];
	if (_swipeKey) { // a revealed action row closes on the next touch elsewhere
		_dismissedSwipe = YES;
		if (!_editing) { [self macbox_hideSwipe]; return; }
		if (![MBKeyOf(ip) isEqual:_swipeKey]) { [self macbox_hideSwipe]; return; }
	}
	BOOL can = _editing ? _selectDuringEdit : _allowsSelection;
	if (ip && can) {
		id<UITableViewDelegate> dg = [self delegate];
		if ([dg respondsToSelector:@selector(tableView:shouldHighlightRowAtIndexPath:)] && ![dg tableView:self shouldHighlightRowAtIndexPath:ip]) return;
		_touchKey = MBKeyOf(ip);
		[_visible[_touchKey] setHighlighted:YES animated:NO];
		if ([dg respondsToSelector:@selector(tableView:didHighlightRowAtIndexPath:)]) [dg tableView:self didHighlightRowAtIndexPath:ip];
	}
}
- (void)macbox_unhighlight
{
	if (_touchKey == nil) return;
	[_visible[_touchKey] setHighlighted:NO animated:NO];
	id<UITableViewDelegate> dg = [self delegate];
	if ([dg respondsToSelector:@selector(tableView:didUnhighlightRowAtIndexPath:)]) [dg tableView:self didUnhighlightRowAtIndexPath:MBPath(_touchKey)];
}
- (void)touchesMoved:(NSSet *)touches withEvent:(UIEvent *)event
{
	UITouch *t = [touches anyObject];
	CGPoint w = [t locationInView:nil];
	CGFloat dx = w.x - _touchStart.x, dy = w.y - _touchStart.y;
	if (!_swipeDecided && hypot(dx, dy) > 8) {
		_swipeDecided = YES;
		_swiping = !_editing && dx < 0 && fabs(dx) > 1.5 * fabs(dy) && _trackingCell != nil;
	}
	if (_swiping) {
		[self macbox_unhighlight]; _touchKey = nil;
		return; // the scroll view does not move during a horizontal swipe
	}
	[super touchesMoved:touches withEvent:event];
	if ([self isDragging] && _touchKey) { [self macbox_unhighlight]; _touchKey = nil; }
}
- (void)touchesEnded:(NSSet *)touches withEvent:(UIEvent *)event
{
	UITouch *t = [touches anyObject];
	if (_swiping) {
		_swiping = NO;
		[super touchesCancelled:touches withEvent:event];
		CGFloat dx = [t locationInView:nil].x - _touchStart.x;
		NSIndexPath *ip = [self indexPathForCell:_trackingCell];
		if (dx < -40 && ip) [self macbox_revealActionsFor:ip];
		_trackingCell = nil;
		return;
	}
	BOOL dragged = [self isDragging];
	[super touchesEnded:touches withEvent:event];
	NSNumber *k = _touchKey;
	[self macbox_unhighlight];
	_touchKey = nil;
	_trackingCell = nil;
	if (!dragged && k && !_dismissedSwipe) [self macbox_userSelect:MBPath(k)];
	[self macbox_tile];
}
- (void)touchesCancelled:(NSSet *)touches withEvent:(UIEvent *)event
{
	[super touchesCancelled:touches withEvent:event];
	[self macbox_unhighlight];
	_touchKey = nil;
	_swiping = NO;
	_trackingCell = nil;
	[self macbox_tile];
}
@end

// =============================================================================================
@implementation UITableViewController {
	UITableViewStyle _tvStyle;
	BOOL _noClear;
	id _refresh;
}
- (instancetype)initWithStyle:(UITableViewStyle)style { self = [super init]; if (self) _tvStyle = style; return self; }
- (instancetype)init { return [self initWithStyle:UITableViewStylePlain]; }
- (instancetype)initWithNibName:(NSString *)n bundle:(NSBundle *)b { self = [super initWithNibName:n bundle:b]; return self; }
- (void)loadView
{
	if ([self nibName]) { [super loadView]; if ([self isViewLoaded] && [[self view] isKindOfClass:[UITableView class]]) return; }
	UITableView *tv = [[UITableView alloc] initWithFrame:CGRectMake(0, 0, 320, 480) style:_tvStyle];
	[tv setDataSource:self];
	[tv setDelegate:self];
	[self setView:tv];
}
- (UITableView *)tableView { UIView *v = [self view]; return [v isKindOfClass:[UITableView class]] ? (UITableView *)v : nil; }
- (void)setTableView:(UITableView *)tv { [self setView:tv]; }
- (BOOL)clearsSelectionOnViewWillAppear { return !_noClear; }
- (void)setClearsSelectionOnViewWillAppear:(BOOL)v { _noClear = !v; }
- (id)refreshControl { return _refresh; }
- (void)setRefreshControl:(id)r { _refresh = r; [[self tableView] setRefreshControl:r]; }
- (void)viewWillAppear:(BOOL)animated
{
	[super viewWillAppear:animated];
	UITableView *tv = [self tableView];
	if ([tv numberOfSections] == 0 || [tv visibleCells].count == 0) [tv setNeedsLayout];
	if (!_noClear) for (NSIndexPath *p in [tv indexPathsForSelectedRows]) [tv deselectRowAtIndexPath:p animated:animated];
}
- (void)setEditing:(BOOL)editing animated:(BOOL)animated
{
	[super setEditing:editing animated:animated];
	[[self tableView] setEditing:editing animated:animated];
}
- (NSInteger)tableView:(UITableView *)tableView numberOfRowsInSection:(NSInteger)section { return 0; }
- (UITableViewCell *)tableView:(UITableView *)tableView cellForRowAtIndexPath:(NSIndexPath *)indexPath { return nil; }
@end
