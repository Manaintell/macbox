// MacboxUIKitNavigation.m - compiled INTO UIKit.framework by runtime/uikit/build-uikit.sh.
//
// UINavigationController, UINavigationBar, UINavigationItem, UIBarItem and UIBarButtonItem,
// clean-room from Apple's public UIKit documentation. Darling's UIKit (0f49f030) has none of them.
//   - The controller's view holds a 44 pt UINavigationBar at the top and the top controller's view
//     below it (no translucent extension under the bar, so safe-area insets stay zero).
//   - Push/pop/setViewControllers run the appearance callbacks in UIKit's order:
//     viewWillDisappear(old), viewWillAppear(new), viewDidDisappear(old), viewDidAppear(new),
//     with willMove/didMoveToParentViewController and the delegate's willShow/didShow around them.
//     Animated ones slide on the animation engine (did* callbacks at the end); others are immediate.
//   - The bar shows a back button (chevron and the previous item's back title) unless hidden,
//     left and right bar button items (title, system item, image or custom view), and the top
//     item's titleView or title (falling back to the controller's title). Bar buttons are
//     UIControls, so they take part in the touch pipeline (highlight, TouchUpInside).
// MACBOX_UIKIT_TRACE=nav prints push/pop operations.
#import "MacboxUIKitInternal.h"
#import <UIKit/UITabBarController.h>
#import <UIKit/UINavigationController.h>
#import <UIKit/UIImageView.h>
#import "UIKitPrivate.h"

static NSString *const MBBarItemDidChange = @"MacboxBarItemDidChange";
static void MBBarChanged(id item) { [[NSNotificationCenter defaultCenter] postNotificationName:MBBarItemDidChange object:item]; }

// ---------------------------------------------------------------------------------------------
@implementation UIBarItem {
	BOOL _disabled;
	NSString *_title;
	UIImage *_image;
	NSInteger _tag;
}
- (BOOL)isEnabled { return !_disabled; }
- (void)setEnabled:(BOOL)e { _disabled = !e; MBBarChanged(self); }
- (NSString *)title { return _title; }
- (void)setTitle:(NSString *)t { _title = [t copy]; MBBarChanged(self); }
- (UIImage *)image { return _image; }
- (void)setImage:(UIImage *)i { _image = i; MBBarChanged(self); }
- (NSInteger)tag { return _tag; }
- (void)setTag:(NSInteger)t { _tag = t; }
@end

@implementation UIBarButtonItem {
	UIBarButtonItemStyle _style;
	CGFloat _width;
	UIView *_customView;
	__weak id _target;
	SEL _action;
	UIColor *_tint;
	NSInteger _system; // -1: not a system item
}
- (instancetype)init { self = [super init]; if (self) _system = -1; return self; }
- (instancetype)initWithTitle:(NSString *)title style:(UIBarButtonItemStyle)style target:(id)target action:(SEL)action
{
	self = [self init];
	if (self) { [self setTitle:title]; _style = style; _target = target; _action = action; }
	return self;
}
- (instancetype)initWithImage:(UIImage *)image style:(UIBarButtonItemStyle)style target:(id)target action:(SEL)action
{
	self = [self init];
	if (self) { [self setImage:image]; _style = style; _target = target; _action = action; }
	return self;
}
static NSString *MBSystemItemTitle(UIBarButtonSystemItem s)
{
	switch (s) {
	case UIBarButtonSystemItemDone: return @"Done";
	case UIBarButtonSystemItemCancel: return @"Cancel";
	case UIBarButtonSystemItemEdit: return @"Edit";
	case UIBarButtonSystemItemSave: return @"Save";
	case UIBarButtonSystemItemUndo: return @"Undo";
	case UIBarButtonSystemItemRedo: return @"Redo";
	case UIBarButtonSystemItemClose: return @"Close";
	case UIBarButtonSystemItemCompose: return @"Compose";
	case UIBarButtonSystemItemReply: return @"Reply";
	case UIBarButtonSystemItemAction: return @"Share";
	case UIBarButtonSystemItemOrganize: return @"Organize";
	case UIBarButtonSystemItemBookmarks: return @"Bookmarks";
	case UIBarButtonSystemItemSearch: return @"Search";
	case UIBarButtonSystemItemRefresh: return @"Refresh";
	case UIBarButtonSystemItemStop: return @"Stop";
	case UIBarButtonSystemItemCamera: return @"Camera";
	case UIBarButtonSystemItemTrash: return @"Delete";
	case UIBarButtonSystemItemPlay: return @"Play";
	case UIBarButtonSystemItemPause: return @"Pause";
	case UIBarButtonSystemItemRewind: return @"Rewind";
	case UIBarButtonSystemItemFastForward: return @"Forward";
	default: return nil;
	}
}
- (instancetype)initWithBarButtonSystemItem:(UIBarButtonSystemItem)item target:(id)target action:(SEL)action
{
	self = [self init];
	if (self) {
		_system = item; _target = target; _action = action;
		if (item == UIBarButtonSystemItemDone || item == UIBarButtonSystemItemSave) _style = UIBarButtonItemStyleDone;
	}
	return self;
}
- (instancetype)initWithCustomView:(UIView *)v { self = [self init]; if (self) _customView = v; return self; }
+ (instancetype)flexibleSpaceItem { return [[self alloc] initWithBarButtonSystemItem:UIBarButtonSystemItemFlexibleSpace target:nil action:NULL]; }
+ (instancetype)fixedSpaceItemOfWidth:(CGFloat)w { UIBarButtonItem *i = [[self alloc] initWithBarButtonSystemItem:UIBarButtonSystemItemFixedSpace target:nil action:NULL]; i.width = w; return i; }
- (NSString *)title { NSString *t = [super title]; return t ?: (_system >= 0 ? MBSystemItemTitle((UIBarButtonSystemItem)_system) : nil); }
- (UIBarButtonItemStyle)style { return _style; }
- (void)setStyle:(UIBarButtonItemStyle)s { _style = s; MBBarChanged(self); }
- (CGFloat)width { return _width; }
- (void)setWidth:(CGFloat)w { _width = w; MBBarChanged(self); }
- (UIView *)customView { return _customView; }
- (void)setCustomView:(UIView *)v { _customView = v; MBBarChanged(self); }
- (id)target { return _target; }
- (void)setTarget:(id)t { _target = t; }
- (SEL)action { return _action; }
- (void)setAction:(SEL)a { _action = a; }
- (UIColor *)tintColor { return _tint; }
- (void)setTintColor:(UIColor *)c { _tint = c; MBBarChanged(self); }
- (BOOL)macbox_isSystemItem { return _system >= 0; }
- (UIBarButtonSystemItem)macbox_systemItem { return (UIBarButtonSystemItem)_system; }
@end

// ---------------------------------------------------------------------------------------------
@interface UINavigationItem ()
@property (nonatomic, weak) UIViewController *macbox_viewController;
@end
@implementation UINavigationItem {
	NSString *_title, *_prompt, *_backTitle;
	UIView *_titleView;
	UIBarButtonItem *_backItem;
	BOOL _hidesBack, _supplement, _hidesSearch;
	NSArray *_left, *_right;
	NSInteger _largeMode;
	id _search;
}
- (instancetype)initWithTitle:(NSString *)title { self = [super init]; if (self) _title = [title copy]; return self; }
- (NSString *)title { return _title; }
- (void)setTitle:(NSString *)t { _title = [t copy]; MBBarChanged(self); }
- (NSString *)macbox_displayTitle { return _title ?: [self.macbox_viewController title]; }
- (UIView *)titleView { return _titleView; }
- (void)setTitleView:(UIView *)v { _titleView = v; MBBarChanged(self); }
- (NSString *)prompt { return _prompt; }
- (void)setPrompt:(NSString *)p { _prompt = [p copy]; }
- (UIBarButtonItem *)backBarButtonItem { return _backItem; }
- (void)setBackBarButtonItem:(UIBarButtonItem *)i { _backItem = i; MBBarChanged(self); }
- (NSString *)backButtonTitle { return _backTitle; }
- (void)setBackButtonTitle:(NSString *)t { _backTitle = [t copy]; MBBarChanged(self); }
- (BOOL)hidesBackButton { return _hidesBack; }
- (void)setHidesBackButton:(BOOL)h { _hidesBack = h; MBBarChanged(self); }
- (void)setHidesBackButton:(BOOL)h animated:(BOOL)a { [self setHidesBackButton:h]; }
- (NSArray *)leftBarButtonItems { return _left; }
- (void)setLeftBarButtonItems:(NSArray *)items { _left = [items copy]; MBBarChanged(self); }
- (NSArray *)rightBarButtonItems { return _right; }
- (void)setRightBarButtonItems:(NSArray *)items { _right = [items copy]; MBBarChanged(self); }
- (void)setLeftBarButtonItems:(NSArray *)items animated:(BOOL)a { [self setLeftBarButtonItems:items]; }
- (void)setRightBarButtonItems:(NSArray *)items animated:(BOOL)a { [self setRightBarButtonItems:items]; }
- (BOOL)leftItemsSupplementBackButton { return _supplement; }
- (void)setLeftItemsSupplementBackButton:(BOOL)v { _supplement = v; MBBarChanged(self); }
- (UIBarButtonItem *)leftBarButtonItem { return [_left firstObject]; }
- (void)setLeftBarButtonItem:(UIBarButtonItem *)i { [self setLeftBarButtonItems:i ? @[i] : nil]; }
- (UIBarButtonItem *)rightBarButtonItem { return [_right firstObject]; }
- (void)setRightBarButtonItem:(UIBarButtonItem *)i { [self setRightBarButtonItems:i ? @[i] : nil]; }
- (void)setLeftBarButtonItem:(UIBarButtonItem *)i animated:(BOOL)a { [self setLeftBarButtonItem:i]; }
- (void)setRightBarButtonItem:(UIBarButtonItem *)i animated:(BOOL)a { [self setRightBarButtonItem:i]; }
- (UINavigationItemLargeTitleDisplayMode)largeTitleDisplayMode { return (UINavigationItemLargeTitleDisplayMode)_largeMode; }
- (void)setLargeTitleDisplayMode:(UINavigationItemLargeTitleDisplayMode)m { _largeMode = m; }
- (id)searchController { return _search; }
- (void)setSearchController:(id)s { _search = s; }
- (BOOL)hidesSearchBarWhenScrolling { return _hidesSearch; }
- (void)setHidesSearchBarWhenScrolling:(BOOL)v { _hidesSearch = v; }
@end

// ---------------------------------------------------------------------------------------------
// A button in the bar: a bar button item, or the back button (item == nil, backTitle set).
@interface MBBarButton : UIControl
@property (nonatomic, strong) UIBarButtonItem *item;
@property (nonatomic, copy) NSString *backTitle;
@property (nonatomic, weak) UINavigationBar *bar;
@end

@interface UINavigationBar ()
@property (nonatomic, weak) UINavigationController *macbox_nav;
- (void)macbox_reload;
- (void)macbox_backTapped:(id)sender;
@end

static UIFont *MBBarFont(BOOL bold) { return bold ? [UIFont boldSystemFontOfSize:17] : [UIFont systemFontOfSize:17]; }

@implementation MBBarButton
- (BOOL)macbox_isPlus { return self.item && [self.item macbox_isSystemItem] && [self.item macbox_systemItem] == UIBarButtonSystemItemAdd && [self.item.title length] == 0; }
- (CGSize)intrinsicContentSize
{
	if (self.item == nil) return CGSizeMake(12 + 6 + MBTextSize(self.backTitle, MBBarFont(NO)).width, 44);
	if ([self macbox_isPlus]) return CGSizeMake(30, 44);
	if (self.item.image && [self.item.title length] == 0) return CGSizeMake(fmax(30, [self.item.image size].width + 8), 44);
	CGFloat w = MBTextSize(self.item.title ?: @"", MBBarFont(self.item.style == UIBarButtonItemStyleDone)).width;
	if (self.item.width > 0) w = self.item.width;
	return CGSizeMake(w + 8, 44);
}
- (void)drawRect:(NSRect)r
{
	CGContextRef c = UIGraphicsGetCurrentContext();
	NSRect b = [self bounds];
	UIColor *tint = self.item.tintColor ?: MBTintColor(self);
	BOOL enabled = self.item == nil || [self.item isEnabled];
	if (!enabled) tint = [UIColor colorWithWhite:0.7 alpha:1];
	else if ([self isHighlighted]) tint = [tint colorWithAlphaComponent:0.3];
	MBSetStroke(c, tint);
	if (self.item == nil) {
		// chevron "<" then the back title
		CGFloat cy = floor(b.size.height / 2);
		CGContextSetLineWidth(c, 3);
		CGContextBeginPath(c);
		CGContextMoveToPoint(c, 11, cy - 10);
		CGContextAddLineToPoint(c, 2, cy);
		CGContextAddLineToPoint(c, 11, cy + 10);
		CGContextStrokePath(c);
		UIFont *f = MBBarFont(NO);
		MBDrawText(self.backTitle, f, tint, CGPointMake(18, floor((b.size.height - MBLineHeight(f)) / 2)));
		return;
	}
	if ([self macbox_isPlus]) {
		CGFloat cx = floor(b.size.width / 2), cy = floor(b.size.height / 2);
		CGContextSetLineWidth(c, 2.5);
		CGContextBeginPath(c);
		CGContextMoveToPoint(c, cx - 10, cy); CGContextAddLineToPoint(c, cx + 10, cy);
		CGContextMoveToPoint(c, cx, cy - 10); CGContextAddLineToPoint(c, cx, cy + 10);
		CGContextStrokePath(c);
		return;
	}
	if (self.item.image && [self.item.title length] == 0) {
		CGSize s = [self.item.image size];
		MBDrawImage(c, [self.item.image CGImage], CGRectMake(floor((b.size.width - s.width) / 2), floor((b.size.height - s.height) / 2), s.width, s.height));
		return;
	}
	UIFont *f = MBBarFont(self.item.style == UIBarButtonItemStyleDone);
	NSString *t = self.item.title ?: @"";
	CGSize s = MBTextSize(t, f);
	MBDrawText(t, f, tint, CGPointMake(floor((b.size.width - s.width) / 2), floor((b.size.height - MBLineHeight(f)) / 2)));
}
- (void)fire:(id)sender
{
	if (self.item == nil) { [self.bar macbox_backTapped:self]; return; }
	if (![self.item isEnabled] || self.item.action == NULL) return;
	if (MacboxUIKitTrace("nav")) fprintf(stderr, "[uikit-nav] bar button \"%s\"\n", [self.item.title ?: @"(image)" UTF8String]);
	[[UIApplication sharedApplication] sendAction:self.item.action to:self.item.target from:self.item forEvent:nil];
}
@end

// ---------------------------------------------------------------------------------------------
@implementation UINavigationBar {
	NSMutableArray *_ownItems;
	__weak id<UINavigationBarDelegate> _delegate;
	UIColor *_barTint;
	NSDictionary *_titleAttrs, *_largeAttrs;
	BOOL _large, _opaqueBar;
	NSInteger _barStyle;
	NSRect _titleRect;
	NSMutableArray *_buttons;
	NSUInteger _leftCount;
	UIView *_titleView;
}
- (instancetype)initWithFrame:(CGRect)frame
{
	self = [super initWithFrame:frame];
	if (self) {
		_ownItems = [NSMutableArray array];
		_buttons = [NSMutableArray array];
		[[NSNotificationCenter defaultCenter] addObserver:self selector:@selector(itemChanged:) name:MBBarItemDidChange object:nil];
	}
	return self;
}
- (void)dealloc { [[NSNotificationCenter defaultCenter] removeObserver:self]; }
- (void)itemChanged:(NSNotification *)n { [self macbox_reload]; }
- (NSArray *)items
{
	UINavigationController *nav = self.macbox_nav;
	if (nav) { NSMutableArray *a = [NSMutableArray array]; for (UIViewController *vc in [nav viewControllers]) [a addObject:[vc navigationItem]]; return a; }
	return [_ownItems copy];
}
- (UINavigationItem *)topItem { return [[self items] lastObject]; }
- (UINavigationItem *)backItem { NSArray *a = [self items]; return [a count] > 1 ? a[[a count] - 2] : nil; }
- (void)setItems:(NSArray *)items animated:(BOOL)a { _ownItems = [items mutableCopy] ?: [NSMutableArray array]; [self macbox_reload]; }
- (void)pushNavigationItem:(UINavigationItem *)item animated:(BOOL)a { [_ownItems addObject:item]; [self macbox_reload]; }
- (UINavigationItem *)popNavigationItemAnimated:(BOOL)a
{
	UINavigationItem *top = [_ownItems lastObject];
	if (top) [_ownItems removeLastObject];
	[self macbox_reload];
	return top;
}
- (id<UINavigationBarDelegate>)delegate { return _delegate; }
- (void)setDelegate:(id<UINavigationBarDelegate>)d { _delegate = d; }
- (UIColor *)barTintColor { return _barTint; }
- (void)setBarTintColor:(UIColor *)c { _barTint = c; [self setNeedsDisplay:YES]; }
- (NSDictionary *)titleTextAttributes { return _titleAttrs; }
- (void)setTitleTextAttributes:(NSDictionary *)a { _titleAttrs = [a copy]; [self setNeedsDisplay:YES]; }
- (NSDictionary *)largeTitleTextAttributes { return _largeAttrs; }
- (void)setLargeTitleTextAttributes:(NSDictionary *)a { _largeAttrs = [a copy]; }
- (BOOL)prefersLargeTitles { return _large; }
- (void)setPrefersLargeTitles:(BOOL)v { _large = v; }
- (BOOL)isTranslucent { return !_opaqueBar; }
- (void)setTranslucent:(BOOL)v { _opaqueBar = !v; }
- (NSInteger)barStyle { return _barStyle; }
- (void)setBarStyle:(NSInteger)s { _barStyle = s; }
- (CGSize)intrinsicContentSize { return CGSizeMake(UIViewNoIntrinsicMetric, 44); }
- (CGSize)sizeThatFits:(CGSize)size { return CGSizeMake(size.width < 1e5 ? size.width : [self bounds].size.width, 44); }

- (void)macbox_backTapped:(id)sender
{
	UINavigationController *nav = self.macbox_nav;
	if (MacboxUIKitTrace("nav")) fprintf(stderr, "[uikit-nav] back button\n");
	if (nav) { [nav popViewControllerAnimated:YES]; return; }
	UINavigationItem *top = [self topItem];
	id d = _delegate;
	if ([d respondsToSelector:@selector(navigationBar:shouldPopItem:)] && ![d navigationBar:self shouldPopItem:top]) return;
	[self popNavigationItemAnimated:YES];
	if ([d respondsToSelector:@selector(navigationBar:didPopItem:)]) [d navigationBar:self didPopItem:top];
}

static NSString *MBBackTitle(UINavigationItem *back)
{
	NSString *t = back.backBarButtonItem.title ?: back.backButtonTitle ?: [back macbox_displayTitle];
	return [t length] ? t : @"Back";
}

// Item changes rebuild the bar's button views (macbox_reload); -layoutSubviews only positions them,
// so a layout pass never replaces a button while it is being touched.
- (void)macbox_reload
{
	for (NSView *v in [_buttons copy]) [v removeFromSuperview];
	[_buttons removeAllObjects];
	[_titleView removeFromSuperview];
	_titleView = nil;
	UINavigationItem *top = [self topItem], *back = [self backItem];
	BOOL showBack = back != nil && ![top hidesBackButton] && ([[top leftBarButtonItems] count] == 0 || [top leftItemsSupplementBackButton]);
	if (showBack) {
		MBBarButton *bb = [[MBBarButton alloc] initWithFrame:CGRectZero];
		bb.backTitle = MBBackTitle(back);
		bb.bar = self;
		[bb addTarget:bb action:@selector(fire:) forControlEvents:UIControlEventTouchUpInside];
		[_buttons addObject:bb];
	}
	_leftCount = [_buttons count];
	for (UIBarButtonItem *it in [top leftBarButtonItems]) [_buttons addObject:[self viewForItem:it]];
	_leftCount = [_buttons count];
	for (UIBarButtonItem *it in [top rightBarButtonItems]) [_buttons addObject:[self viewForItem:it]];
	for (UIView *v in _buttons) [self addSubview:v];
	if ([top titleView]) { _titleView = [top titleView]; [self addSubview:_titleView]; }
	[self setNeedsLayout];
	[self setNeedsDisplay:YES];
	MacboxUIKitScheduleUpdate();
}

- (void)layoutSubviews
{
	NSRect b = [self bounds];
	CGFloat W = b.size.width, H = 44;
	CGFloat left = 8, right = W - 8;
	for (NSUInteger i = 0; i < [_buttons count]; i++) {
		UIView *v = _buttons[i];
		CGSize s = [v isKindOfClass:[MBBarButton class]] ? [v intrinsicContentSize] : [v frame].size;
		if ([v isKindOfClass:[MBBarButton class]] && [(MBBarButton *)v item] == nil) {
			s.width = fmin(s.width, W / 3 + 18);
			[v setFrame:NSMakeRect(left - 4, 0, s.width, H)];
			left += s.width + 4;
		} else if (i < _leftCount) {
			[v setFrame:NSMakeRect(left, floor((H - s.height) / 2), s.width, s.height)];
			left += s.width + 8;
		}
	}
	for (NSUInteger i = _leftCount; i < [_buttons count]; i++) {
		UIView *v = _buttons[i];
		CGSize s = [v isKindOfClass:[MBBarButton class]] ? [v intrinsicContentSize] : [v frame].size;
		right -= s.width;
		[v setFrame:NSMakeRect(right, floor((H - s.height) / 2), s.width, s.height)];
		right -= 8;
	}
	if (_titleView) {
		CGSize s = [_titleView frame].size;
		if (s.width <= 0 || s.height <= 0) { s = [_titleView intrinsicContentSize]; if (s.width < 0) s.width = 120; if (s.height < 0) s.height = 30; }
		[_titleView setFrame:NSMakeRect(floor((W - s.width) / 2), floor((H - s.height) / 2), s.width, s.height)];
	}
	_titleRect = NSMakeRect(left, 0, fmax(0, right - left), H);
	[self setNeedsDisplay:YES];
}

- (UIView *)viewForItem:(UIBarButtonItem *)it
{
	if ([it customView]) return [it customView];
	MBBarButton *b = [[MBBarButton alloc] initWithFrame:CGRectZero];
	b.item = it;
	b.bar = self;
	[b addTarget:b action:@selector(fire:) forControlEvents:UIControlEventTouchUpInside];
	return b;
}

- (void)drawRect:(NSRect)r
{
	CGContextRef c = UIGraphicsGetCurrentContext();
	NSRect b = [self bounds];
	MBSetFill(c, _barTint ?: [UIColor colorWithWhite:0.97 alpha:1]);
	CGContextFillRect(c, b);
	MBSetFill(c, [UIColor colorWithWhite:0.0 alpha:0.3]);
	CGContextFillRect(c, CGRectMake(0, b.size.height - 0.5, b.size.width, 0.5));
	UINavigationItem *top = [self topItem];
	if ([top titleView]) return;
	NSString *title = [top macbox_displayTitle];
	if ([title length] == 0) return;
	UIFont *f = _titleAttrs[NSFontAttributeName] ? nil : [UIFont boldSystemFontOfSize:17];
	UIColor *color = [_titleAttrs[NSForegroundColorAttributeName] isKindOfClass:[UIColor class]] ? _titleAttrs[NSForegroundColorAttributeName] : [UIColor blackColor];
	if (f == nil) f = [UIFont boldSystemFontOfSize:17];
	// centred in the bar, pushed aside by the buttons when they overlap
	CGFloat avail = fmax(_titleRect.size.width, 40);
	NSString *t = MBTruncate(title, f, avail);
	CGSize s = MBTextSize(t, f);
	CGFloat x = floor((b.size.width - s.width) / 2);
	if (x < _titleRect.origin.x) x = _titleRect.origin.x;
	if (x + s.width > NSMaxX(_titleRect)) x = NSMaxX(_titleRect) - s.width;
	MBDrawText(t, f, color, CGPointMake(x, floor((44 - MBLineHeight(f)) / 2)));
}
@end

// ---------------------------------------------------------------------------------------------
@interface UIViewController (MacboxAppearancePrivate)
- (BOOL)macbox_isAppeared;
- (void)macbox_setMovingTo:(BOOL)to from:(BOOL)from;
@end

@interface MBNavView : UIView
@property (nonatomic, weak) UINavigationController *nav;
@end

@interface UINavigationController ()
- (void)macbox_layout;
@end

@interface UINavigationController (MacboxNavViewPrivate)
- (CGFloat)macbox_barTop;
@end
@implementation MBNavView
- (void)layoutSubviews { [self.nav macbox_layout]; }
// The bar's background continues up under the status bar (the safe-area strip above the bar).
- (void)drawRect:(NSRect)r
{
	[super drawRect:r];
	UINavigationController *nav = self.nav;
	CGFloat top = [nav macbox_barTop];
	if (top <= 0 || [nav isNavigationBarHidden]) return;
	CGContextRef c = UIGraphicsGetCurrentContext();
	MBSetFill(c, [[nav navigationBar] barTintColor] ?: [UIColor colorWithWhite:0.97 alpha:1]);
	CGContextFillRect(c, CGRectMake(0, 0, [self bounds].size.width, top));
}
@end

@implementation UINavigationController {
	void (^_finishTransition)(void);   // the running slide's completion work (nil when none)
	NSMutableArray *_stack;
	UINavigationBar *_bar;
	BOOL _barHidden, _toolbarHidden, _hidesOnSwipe;
	__weak id<UINavigationControllerDelegate> _delegate;
}

- (instancetype)init
{
	self = [super init];
	if (self) {
		_stack = [NSMutableArray array];
		_bar = [[UINavigationBar alloc] initWithFrame:CGRectMake(0, 0, 320, 44)];
		_bar.macbox_nav = self;
		_toolbarHidden = YES;
	}
	return self;
}
- (instancetype)initWithRootViewController:(UIViewController *)root
{
	self = [self init];
	if (self && root) { [self addChildViewController:root]; [_stack addObject:root]; [root didMoveToParentViewController:self]; }
	return self;
}
- (instancetype)initWithNavigationBarClass:(Class)barClass toolbarClass:(Class)toolbarClass
{
	self = [self init];
	if (self && barClass && [barClass isSubclassOfClass:[UINavigationBar class]]) {
		_bar = [[barClass alloc] initWithFrame:CGRectMake(0, 0, 320, 44)];
		_bar.macbox_nav = self;
	}
	return self;
}
- (instancetype)initWithNibName:(NSString *)n bundle:(NSBundle *)b { return [self init]; }

- (void)loadView
{
	MBNavView *v = [[MBNavView alloc] initWithFrame:CGRectMake(0, 0, 320, 480)];
	v.nav = self;
	[v setBackgroundColor:[UIColor whiteColor]];
	[self setView:v];
	[v addSubview:_bar];
	[self macbox_installTop];
}

// The bar sits below the status bar: at the top safe-area inset of the controller's view.
- (CGFloat)macbox_barTop { return [self isViewLoaded] ? MBSafeAreaInsets([self view]).top : 0; }
// navigationItem.searchController: its search bar sits under the navigation bar.
- (UIView *)macbox_searchBar
{
	id sc = [[[_stack lastObject] navigationItem] searchController];
	return [sc respondsToSelector:@selector(searchBar)] ? [sc searchBar] : nil;
}
- (CGRect)macbox_contentRect
{
	NSRect b = [[self view] bounds];
	CGFloat top = _barHidden ? 0 : [self macbox_barTop] + 44;
	if (!_barHidden && [self macbox_searchBar]) top += 56;
	return CGRectMake(0, top, b.size.width, fmax(0, b.size.height - top));
}

// Keep exactly the top controller's view in the content area.
- (void)macbox_installTop
{
	if (![self isViewLoaded]) return;
	UIView *root = [self view];
	UIViewController *top = [_stack lastObject];
	for (UIViewController *vc in _stack) {
		if (vc != top && [vc isViewLoaded] && [[vc view] superview] == root) [[vc view] removeFromSuperview];
	}
	if (top) {
		UIView *v = [top view];
		if ([v superview] != root) {
			[v setAutoresizingMask:NSViewWidthSizable | NSViewHeightSizable];
			[root addSubview:v positioned:NSWindowBelow relativeTo:_bar];
			UIWindow *w = MBWindowOf(root);
			if (w) [v attachToWindow:w];
		}
		[v setFrame:[self macbox_contentRect]];
		[v setNeedsLayout];
	}
	[_bar setHidden:_barHidden];
	[_bar macbox_reload];
}

- (void)macbox_layout
{
	NSRect b = [[self view] bounds];
	CGFloat barTop = [self macbox_barTop];
	if (barTop > 0) [[self view] setNeedsDisplayInRect:NSMakeRect(0, 0, b.size.width, barTop)];
	[_bar setFrame:NSMakeRect(0, barTop, b.size.width, 44)];
	UIView *search = [self macbox_searchBar];
	for (NSView *v in [[[self view] subviews] copy]) if (v != search && [v isKindOfClass:NSClassFromString(@"UISearchBar")] && [v superview] == [self view] && objc_getAssociatedObject(v, "macboxNavSearch")) [v removeFromSuperview];
	if (search && !_barHidden) {
		if ([search superview] != [self view]) {
			[[self view] addSubview:search positioned:NSWindowBelow relativeTo:_bar];
			objc_setAssociatedObject(search, "macboxNavSearch", @YES, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
		}
		[search setFrame:NSMakeRect(0, barTop + 44, b.size.width, 56)];
	}
	UIViewController *top = [_stack lastObject];
	if (top && [top isViewLoaded]) [[top view] setFrame:[self macbox_contentRect]];
}

- (void)macbox_refreshBar { [_bar macbox_reload]; }
- (NSArray *)macbox_appearanceChildren { UIViewController *t = [_stack lastObject]; return t ? @[t] : @[]; }

- (UINavigationBar *)navigationBar { return _bar; }
- (UIViewController *)topViewController { return [_stack lastObject]; }
- (UIViewController *)visibleViewController { return [self presentedViewController] ?: [_stack lastObject]; }
- (NSArray *)viewControllers { return [_stack copy]; }
- (void)setViewControllers:(NSArray *)vcs { [self setViewControllers:vcs animated:NO]; }
- (id<UINavigationControllerDelegate>)delegate { return _delegate; }
- (void)setDelegate:(id<UINavigationControllerDelegate>)d { _delegate = d; }
- (BOOL)isNavigationBarHidden { return _barHidden; }
- (void)setNavigationBarHidden:(BOOL)h { [self setNavigationBarHidden:h animated:NO]; }
- (void)setNavigationBarHidden:(BOOL)h animated:(BOOL)a { _barHidden = h; [self macbox_installTop]; MacboxUIKitScheduleUpdate(); }
- (BOOL)isToolbarHidden { return _toolbarHidden; }
- (void)setToolbarHidden:(BOOL)h { _toolbarHidden = h; }
- (void)setToolbarHidden:(BOOL)h animated:(BOOL)a { _toolbarHidden = h; }
- (id)interactivePopGestureRecognizer { return nil; }
- (BOOL)hidesBarsOnSwipe { return _hidesOnSwipe; }
- (void)setHidesBarsOnSwipe:(BOOL)v { _hidesOnSwipe = v; }

// Replace the visible top controller, with appearance callbacks if the navigation controller is
// on screen. `incoming` is already in the stack (push / pop / set happened before this call).
- (void)macbox_finishTransition
{
	void (^f)(void) = _finishTransition;
	_finishTransition = nil;
	if (f) f();
}

// Returns YES when the outgoing view stays on screen for a slide (the caller must not remove it;
// the slide's completion does).
- (BOOL)macbox_transitionFrom:(UIViewController *)old to:(UIViewController *)incoming animated:(BOOL)animated
{
	[self macbox_finishTransition]; // a slide still running ends now
	id<UINavigationControllerDelegate> d = _delegate;
	BOOL onScreen = [self isViewLoaded] && [self macbox_isAppeared];
	if (incoming) (void)[incoming view]; // viewDidLoad before willShow and the appearance callbacks
	if (incoming && [d respondsToSelector:@selector(navigationController:willShowViewController:animated:)])
		[d navigationController:self willShowViewController:incoming animated:animated];
	if (onScreen && old != incoming) {
		[old beginAppearanceTransition:NO animated:animated];
		[incoming beginAppearanceTransition:YES animated:animated];
	}
	UIView *root = [self viewIfLoaded];
	if (animated && onScreen && old && incoming && old != incoming && MBAnimationsAllowed() && [old isViewLoaded] && [[old view] superview] == root) {
		// UIKit's slide: a push brings the new view in from the right edge while the old one moves a
		// third of the way left; a pop the reverse. did* callbacks and didShow come at the end.
		BOOL push = [_stack containsObject:old];
		UIView *ov = [old view], *nv = [incoming view];
		[nv setAutoresizingMask:NSViewWidthSizable | NSViewHeightSizable];
		if ([nv superview] != root) {
			[root addSubview:nv positioned:push ? NSWindowAbove : NSWindowBelow relativeTo:ov];
			UIWindow *w = MBWindowOf(root);
			if (w) [nv attachToWindow:w];
		}
		CGRect cr = [self macbox_contentRect];
		CGFloat W = cr.size.width;
		[UIView performWithoutAnimation:^{ [nv setFrame:cr]; [ov setFrame:cr]; }];
		[_bar setHidden:_barHidden];
		[_bar macbox_reload];
		[[[self tabBarController] viewIfLoaded] setNeedsLayout];
		MacboxUIKitUpdateNow(root);
		[UIView performWithoutAnimation:^{ [nv setFrame:NSOffsetRect(cr, push ? W : -floor(W / 3), 0)]; }];
		__weak UINavigationController *weakSelf = self;
		_finishTransition = ^{
			UINavigationController *me = weakSelf;
			MBAnimRemoveAll(nv);
			MBAnimRemoveAll(ov);
			if (me && [ov superview] == root && [[me topViewController] viewIfLoaded] != ov) [ov removeFromSuperview];
			[UIView performWithoutAnimation:^{ [ov setFrame:cr]; }];
			[me macbox_installTop];
			[old endAppearanceTransition];
			[incoming endAppearanceTransition];
			id<UINavigationControllerDelegate> dd = me ? me->_delegate : nil;
			if ([dd respondsToSelector:@selector(navigationController:didShowViewController:animated:)])
				[dd navigationController:me didShowViewController:incoming animated:YES];
			MacboxUIKitScheduleUpdate();
		};
		if (MacboxUIKitTrace("nav")) fprintf(stderr, "[uikit-nav] slide %s %s -> %s\n", push ? "push" : "pop", object_getClassName(old), object_getClassName(incoming));
		[UIView animateWithDuration:0.35 delay:0 options:UIViewAnimationOptionCurveEaseOut animations:^{
			[nv setFrame:cr];
			[ov setFrame:NSOffsetRect(cr, push ? -floor(W / 3) : W, 0)];
		} completion:^(BOOL finished) { [weakSelf macbox_finishTransition]; }];
		return YES;
	}
	[self macbox_installTop];
	[[[self tabBarController] viewIfLoaded] setNeedsLayout]; // hidesBottomBarWhenPushed
	if (onScreen) MacboxUIKitUpdateNow([self view]);
	else MacboxUIKitScheduleUpdate();
	if (onScreen && old != incoming) {
		[old endAppearanceTransition];
		[incoming endAppearanceTransition];
	}
	if (incoming && [d respondsToSelector:@selector(navigationController:didShowViewController:animated:)])
		[d navigationController:self didShowViewController:incoming animated:animated];
	return NO;
}

- (void)pushViewController:(UIViewController *)vc animated:(BOOL)animated
{
	if (vc == nil) return;
	if ([_stack containsObject:vc]) {
		[NSException raise:NSInvalidArgumentException format:@"Pushing the same view controller instance more than once is not supported (%@)", vc];
		return;
	}
	if ([vc isKindOfClass:[UINavigationController class]]) {
		[NSException raise:NSInvalidArgumentException format:@"Pushing a navigation controller is not supported"];
		return;
	}
	if (MacboxUIKitTrace("nav")) fprintf(stderr, "[uikit-nav] push %s (depth %lu)\n", object_getClassName(vc), (unsigned long)[_stack count] + 1);
	UIViewController *old = [_stack lastObject];
	[self addChildViewController:vc];
	[_stack addObject:vc];
	[vc macbox_setMovingTo:YES from:NO];
	[self macbox_transitionFrom:old to:vc animated:animated];
	[vc didMoveToParentViewController:self];
}

- (UIViewController *)popViewControllerAnimated:(BOOL)animated
{
	if ([_stack count] < 2) return nil;
	UIViewController *old = [_stack lastObject];
	if (MacboxUIKitTrace("nav")) fprintf(stderr, "[uikit-nav] pop %s (depth %lu)\n", object_getClassName(old), (unsigned long)[_stack count] - 1);
	[old macbox_setMovingTo:NO from:YES];
	[old willMoveToParentViewController:nil];
	[_stack removeLastObject];
	BOOL sliding = [self macbox_transitionFrom:old to:[_stack lastObject] animated:animated];
	if (!sliding && [old isViewLoaded]) [[old view] removeFromSuperview];
	[old removeFromParentViewController];
	return old;
}

- (NSArray *)popToViewController:(UIViewController *)target animated:(BOOL)animated
{
	NSUInteger i = [_stack indexOfObjectIdenticalTo:target];
	if (i == NSNotFound) {
		[NSException raise:NSInvalidArgumentException format:@"Tried to pop to a view controller that doesn't exist"];
		return nil;
	}
	if (i == [_stack count] - 1) return @[];
	NSArray *popped = [_stack subarrayWithRange:NSMakeRange(i + 1, [_stack count] - i - 1)];
	UIViewController *old = [_stack lastObject];
	for (UIViewController *vc in popped) { [vc macbox_setMovingTo:NO from:YES]; [vc willMoveToParentViewController:nil]; }
	[_stack removeObjectsInRange:NSMakeRange(i + 1, [popped count])];
	BOOL sliding = [self macbox_transitionFrom:old to:target animated:animated];
	for (UIViewController *vc in popped) { if ((!sliding || vc != old) && [vc isViewLoaded]) [[vc view] removeFromSuperview]; [vc removeFromParentViewController]; }
	return popped;
}

- (NSArray *)popToRootViewControllerAnimated:(BOOL)animated
{
	if ([_stack count] == 0) return nil;
	return [self popToViewController:_stack[0] animated:animated];
}

- (void)setViewControllers:(NSArray *)vcs animated:(BOOL)animated
{
	UIViewController *old = [_stack lastObject];
	NSArray *before = [_stack copy];
	for (UIViewController *vc in before)
		if (![vcs containsObject:vc]) { [vc willMoveToParentViewController:nil]; }
	[_stack setArray:vcs ?: @[]];
	for (UIViewController *vc in vcs) if ([vc parentViewController] != self) [self addChildViewController:vc];
	BOOL sliding = [self macbox_transitionFrom:old to:[_stack lastObject] animated:animated];
	for (UIViewController *vc in before)
		if (![vcs containsObject:vc]) { if ((!sliding || vc != old) && [vc isViewLoaded] && [[vc view] superview] == [self view]) [[vc view] removeFromSuperview]; [vc removeFromParentViewController]; }
	for (UIViewController *vc in vcs) if (![before containsObject:vc]) [vc didMoveToParentViewController:self];
}

- (void)setEditing:(BOOL)editing animated:(BOOL)animated
{
	[super setEditing:editing animated:animated];
}
@end
