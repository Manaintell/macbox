// MacboxUIKitTabBar.m - compiled INTO UIKit.framework by runtime/uikit/build-uikit.sh.
//
// UITabBarController, UITabBar and UITabBarItem (see ext/include/UIKit/UITabBarController.h), and
// the glyphs of the UITabBarSystemItem items. Clean-room, from Apple's public UIKit documentation.
// MACBOX_UIKIT_TRACE=tabbar prints selections.
#import "MacboxUIKitInternal.h"
#import <UIKit/UITabBarController.h>
#import <UIKit/UIImageView.h>
#import "UIKitPrivate.h"

static BOOL MBTabTrace(void) { return MacboxUIKitTrace("tabbar"); }
UIImage *MBGlyphImage(NSString *name, CGFloat points); // MacboxUIKitSymbols.m

@interface UIViewController (MacboxAppearancePrivate)
- (BOOL)macbox_isAppeared;
@end
@interface UINavigationItem (MacboxTabPrivate)
- (NSString *)macbox_displayTitle;
@end

// ---------------------------------------------------------------------------------------------
@implementation UITabBarItem {
	UIImage *_selectedImage;
	NSString *_badge;
	UIColor *_badgeColor;
	UIOffset _titleAdjust;
	NSInteger _system;
}
- (instancetype)init { self = [super init]; if (self) _system = -1; return self; }
- (instancetype)initWithTitle:(NSString *)title image:(UIImage *)image tag:(NSInteger)tag
{
	self = [self init];
	if (self) { [self setTitle:title]; [self setImage:image]; [self setTag:tag]; }
	return self;
}
- (instancetype)initWithTitle:(NSString *)title image:(UIImage *)image selectedImage:(UIImage *)selectedImage
{
	self = [self initWithTitle:title image:image tag:0];
	if (self) _selectedImage = selectedImage;
	return self;
}
static NSString *MBSystemTitle(UITabBarSystemItem s)
{
	switch (s) {
	case UITabBarSystemItemMore: return @"More";
	case UITabBarSystemItemFavorites: return @"Favorites";
	case UITabBarSystemItemFeatured: return @"Featured";
	case UITabBarSystemItemTopRated: return @"Top Rated";
	case UITabBarSystemItemRecents: return @"Recents";
	case UITabBarSystemItemContacts: return @"Contacts";
	case UITabBarSystemItemHistory: return @"History";
	case UITabBarSystemItemBookmarks: return @"Bookmarks";
	case UITabBarSystemItemSearch: return @"Search";
	case UITabBarSystemItemDownloads: return @"Downloads";
	case UITabBarSystemItemMostRecent: return @"Most Recent";
	case UITabBarSystemItemMostViewed: return @"Most Viewed";
	}
	return @"";
}
static NSString *MBSystemGlyph(UITabBarSystemItem s)
{
	switch (s) {
	case UITabBarSystemItemMore: return @"ellipsis";
	case UITabBarSystemItemFavorites: case UITabBarSystemItemFeatured: case UITabBarSystemItemTopRated: return @"star.fill";
	case UITabBarSystemItemRecents: case UITabBarSystemItemHistory: case UITabBarSystemItemMostRecent: return @"clock.fill";
	case UITabBarSystemItemContacts: return @"person.crop.circle.fill";
	case UITabBarSystemItemBookmarks: return @"book.fill";
	case UITabBarSystemItemSearch: return @"magnifyingglass";
	case UITabBarSystemItemDownloads: return @"arrow.down.circle.fill";
	case UITabBarSystemItemMostViewed: return @"list.bullet";
	}
	return @"square";
}
- (instancetype)initWithTabBarSystemItem:(UITabBarSystemItem)item tag:(NSInteger)tag
{
	self = [self init];
	if (self) {
		_system = item;
		[super setTitle:MBSystemTitle(item)];
		[super setImage:MBGlyphImage(MBSystemGlyph(item), 25)];
		[self setTag:tag];
	}
	return self;
}
// A system item's title and image cannot be changed (UIKit ignores the setters).
- (void)setTitle:(NSString *)t { if (_system < 0) [super setTitle:t]; }
- (void)setImage:(UIImage *)i { if (_system < 0) [super setImage:i]; }
- (UIImage *)selectedImage { return _selectedImage; }
- (void)setSelectedImage:(UIImage *)i { _selectedImage = i; [[NSNotificationCenter defaultCenter] postNotificationName:@"MacboxBarItemDidChange" object:self]; }
- (NSString *)badgeValue { return _badge; }
- (void)setBadgeValue:(NSString *)b { _badge = [b copy]; [[NSNotificationCenter defaultCenter] postNotificationName:@"MacboxBarItemDidChange" object:self]; }
- (UIColor *)badgeColor { return _badgeColor; }
- (void)setBadgeColor:(UIColor *)c { _badgeColor = c; [[NSNotificationCenter defaultCenter] postNotificationName:@"MacboxBarItemDidChange" object:self]; }
- (UIOffset)titlePositionAdjustment { return _titleAdjust; }
- (void)setTitlePositionAdjustment:(UIOffset)o { _titleAdjust = o; }
@end

// ---------------------------------------------------------------------------------------------
@interface UITabBar ()
@property (nonatomic, weak) UITabBarController *macbox_controller;
@end

@implementation UITabBar {
	NSArray *_items;
	__weak UITabBarItem *_selected;
	__weak id<UITabBarDelegate> _delegate;
	UIColor *_barTint, *_unselectedTint;
	BOOL _opaqueBar;
	UITabBarItemPositioning _positioning;
	UIImage *_bgImage, *_shadowImage;
	NSInteger _pressed;
}
@synthesize macbox_controller;
- (instancetype)initWithFrame:(CGRect)frame
{
	self = [super initWithFrame:frame];
	if (self) {
		_pressed = -1;
		[[NSNotificationCenter defaultCenter] addObserver:self selector:@selector(macbox_itemChanged:) name:@"MacboxBarItemDidChange" object:nil];
	}
	return self;
}
- (void)dealloc { [[NSNotificationCenter defaultCenter] removeObserver:self]; }
- (void)macbox_itemChanged:(NSNotification *)n { if ([_items containsObject:[n object]]) [self setNeedsDisplay:YES]; }
- (id<UITabBarDelegate>)delegate { return _delegate; }
- (void)setDelegate:(id<UITabBarDelegate>)d { _delegate = d; }
- (NSArray *)items { return _items; }
- (void)setItems:(NSArray *)items { _items = [items copy]; if (![_items containsObject:_selected]) _selected = nil; [self setNeedsDisplay:YES]; }
- (void)setItems:(NSArray *)items animated:(BOOL)a { [self setItems:items]; }
- (UITabBarItem *)selectedItem { return _selected; }
- (void)setSelectedItem:(UITabBarItem *)i { _selected = i; [self setNeedsDisplay:YES]; MacboxUIKitScheduleUpdate(); }
- (UIColor *)barTintColor { return _barTint; }
- (void)setBarTintColor:(UIColor *)c { _barTint = c; [self setNeedsDisplay:YES]; }
- (UIColor *)unselectedItemTintColor { return _unselectedTint; }
- (void)setUnselectedItemTintColor:(UIColor *)c { _unselectedTint = c; [self setNeedsDisplay:YES]; }
- (BOOL)isTranslucent { return !_opaqueBar; }
- (void)setTranslucent:(BOOL)v { _opaqueBar = !v; }
- (UITabBarItemPositioning)itemPositioning { return _positioning; }
- (void)setItemPositioning:(UITabBarItemPositioning)p { _positioning = p; [self setNeedsDisplay:YES]; }
- (UIImage *)backgroundImage { return _bgImage; }
- (void)setBackgroundImage:(UIImage *)i { _bgImage = i; [self setNeedsDisplay:YES]; }
- (UIImage *)shadowImage { return _shadowImage; }
- (void)setShadowImage:(UIImage *)i { _shadowImage = i; }
- (CGSize)sizeThatFits:(CGSize)size { return CGSizeMake(size.width < 1e5 ? size.width : [self bounds].size.width, 49); }
- (CGSize)intrinsicContentSize { return CGSizeMake(UIViewNoIntrinsicMetric, 49); }

- (NSArray *)macbox_shownItems { return [_items count] > 5 ? [_items subarrayWithRange:NSMakeRange(0, 5)] : (_items ?: @[]); }
- (CGRect)macbox_slot:(NSUInteger)i
{
	NSUInteger n = [[self macbox_shownItems] count];
	CGFloat W = [self bounds].size.width;
	CGFloat w = n ? floor(W / n) : W;
	return CGRectMake(i * w, 0, i + 1 == n ? W - i * w : w, 49);
}
- (NSString *)macbox_titleFor:(UITabBarItem *)item
{
	if ([item.title length]) return item.title;
	UITabBarController *tbc = self.macbox_controller;
	for (UIViewController *vc in [tbc viewControllers]) {
		if ([vc tabBarItem] != item) continue;
		NSString *t = [vc title];
		if ([t length] == 0 && [vc isKindOfClass:[UINavigationController class]]) {
			UIViewController *root = [[(UINavigationController *)vc viewControllers] firstObject];
			t = [root title] ?: [[root navigationItem] title];
		}
		return t;
	}
	return nil;
}

- (void)drawRect:(NSRect)dirty
{
	CGContextRef c = UIGraphicsGetCurrentContext();
	NSRect b = [self bounds];
	UIColor *bg = [self backgroundColor] ?: _barTint ?: [UIColor colorWithWhite:0.976 alpha:1];
	MBSetFill(c, bg);
	CGContextFillRect(c, b);
	if (_bgImage) MBDrawImage(c, [_bgImage CGImage], b);
	MBSetFill(c, [UIColor colorWithWhite:0 alpha:0.3]);
	CGContextFillRect(c, CGRectMake(0, 0, b.size.width, 0.5));
	UIColor *tint = MBTintColor(self);
	UIColor *off = _unselectedTint ?: MBColor(153, 153, 153, 1);
	NSArray *shown = [self macbox_shownItems];
	UIFont *f = [UIFont systemFontOfSize:10 weight:UIFontWeightMedium];
	for (NSUInteger i = 0; i < [shown count]; i++) {
		UITabBarItem *it = shown[i];
		CGRect slot = [self macbox_slot:i];
		BOOL sel = it == _selected;
		UIColor *col = ![it isEnabled] ? [UIColor colorWithWhite:0.8 alpha:1] : (sel ? tint : off);
		if ((NSInteger)i == _pressed && !sel) col = [col colorWithAlphaComponent:0.6];
		UIImage *img = sel && it.selectedImage ? it.selectedImage : it.image;
		CGFloat imgBottom = 31;
		if (img) {
			if ([img renderingMode] != UIImageRenderingModeAlwaysOriginal) img = [img imageWithTintColor:col];
			CGSize s = [img size];
			CGFloat k = fmin(1, fmin(30 / fmax(s.width, 1), 28 / fmax(s.height, 1)));
			s = CGSizeMake(floor(s.width * k), floor(s.height * k));
			CGRect r = CGRectMake(floor(CGRectGetMidX(slot) - s.width / 2), floor(18 - s.height / 2) + 1, s.width, s.height);
			MBDrawImage(c, [img CGImage], r);
			imgBottom = CGRectGetMaxY(r);
		}
		NSString *t = [self macbox_titleFor:it];
		if ([t length]) {
			t = MBTruncate(t, f, slot.size.width - 4);
			CGSize ts = MBTextSize(t, f);
			UIOffset adj = it.titlePositionAdjustment;
			MBDrawText(t, f, col, CGPointMake(floor(CGRectGetMidX(slot) - ts.width / 2 + adj.horizontal), 33 + adj.vertical));
		}
		if (it.badgeValue) {
			NSString *bv = it.badgeValue;
			UIFont *bf = [UIFont systemFontOfSize:13];
			CGSize bs = [bv length] ? MBTextSize(bv, bf) : CGSizeZero;
			CGFloat h = [bv length] ? 18 : 10, w = fmax(h, bs.width + 10);
			CGRect br = CGRectMake(floor(CGRectGetMidX(slot) + 6), 2, w, h);
			MBFillRoundedRect(c, br, h / 2, it.badgeColor ?: [UIColor systemRedColor]);
			if ([bv length]) MBDrawText(bv, bf, [UIColor whiteColor], CGPointMake(floor(CGRectGetMidX(br) - bs.width / 2), floor(CGRectGetMidY(br) - MBLineHeight(bf) / 2)));
		}
	}
}

- (NSInteger)macbox_indexAt:(CGPoint)p
{
	NSArray *shown = [self macbox_shownItems];
	if (p.y < 0 || p.y > [self bounds].size.height) return -1;
	for (NSUInteger i = 0; i < [shown count]; i++) if (CGRectContainsPoint(CGRectInset([self macbox_slot:i], 0, -60), p)) return (NSInteger)i;
	return -1;
}
- (void)touchesBegan:(NSSet *)touches withEvent:(UIEvent *)event
{
	_pressed = [self macbox_indexAt:[[touches anyObject] locationInView:self]];
	[self setNeedsDisplay:YES];
}
- (void)touchesMoved:(NSSet *)touches withEvent:(UIEvent *)event {}
- (void)touchesCancelled:(NSSet *)touches withEvent:(UIEvent *)event { _pressed = -1; [self setNeedsDisplay:YES]; }
- (void)touchesEnded:(NSSet *)touches withEvent:(UIEvent *)event
{
	NSInteger i = [self macbox_indexAt:[[touches anyObject] locationInView:self]];
	BOOL hit = i >= 0 && i == _pressed;
	_pressed = -1;
	[self setNeedsDisplay:YES];
	if (!hit) return;
	UITabBarItem *it = [self macbox_shownItems][i];
	if (![it isEnabled]) return;
	if (MBTabTrace()) fprintf(stderr, "[uikit-tabbar] tap item %ld \"%s\"\n", (long)i, [[self macbox_titleFor:it] ?: @"" UTF8String]);
	UITabBarController *tbc = self.macbox_controller;
	if (tbc) { [tbc tabBar:self didSelectItem:it]; return; }
	_selected = it;
	id<UITabBarDelegate> d = _delegate;
	if ([d respondsToSelector:@selector(tabBar:didSelectItem:)]) [d tabBar:self didSelectItem:it];
}
@end

// ---------------------------------------------------------------------------------------------
@interface MBTabView : UIView
@property (nonatomic, weak) UITabBarController *tbc;
@end
@interface UITabBarController ()
- (void)macbox_layout;
@end
@implementation MBTabView
- (void)layoutSubviews { [self.tbc macbox_layout]; }
@end

static char kTabItemKey, kTabItemExplicitKey;

@implementation UITabBarController {
	NSArray *_vcs;
	NSUInteger _selected;
	UITabBar *_bar;
	__weak id<UITabBarControllerDelegate> _delegate;
	NSArray *_customizable;
}
- (instancetype)initWithNibName:(NSString *)n bundle:(NSBundle *)b { return [self init]; }
- (instancetype)init
{
	self = [super init];
	if (self) {
		_selected = NSNotFound;
		_bar = [[UITabBar alloc] initWithFrame:CGRectMake(0, 0, 320, 49)];
		_bar.macbox_controller = self;
	}
	return self;
}
- (UITabBar *)tabBar { return _bar; }
- (id<UITabBarControllerDelegate>)delegate { return _delegate; }
- (void)setDelegate:(id<UITabBarControllerDelegate>)d { _delegate = d; }
- (UINavigationController *)moreNavigationController { return nil; }
- (NSArray *)customizableViewControllers { return _customizable; }
- (void)setCustomizableViewControllers:(NSArray *)a { _customizable = [a copy]; }
- (void)loadView
{
	MBTabView *v = [[MBTabView alloc] initWithFrame:CGRectMake(0, 0, 320, 480)];
	v.tbc = self;
	[v setBackgroundColor:[UIColor whiteColor]];
	[self setView:v];
	[v addSubview:_bar];
	[self macbox_install];
}
- (NSArray *)viewControllers { return _vcs; }
- (void)setViewControllers:(NSArray *)vcs { [self setViewControllers:vcs animated:NO]; }
- (void)setViewControllers:(NSArray *)vcs animated:(BOOL)animated
{
	UIViewController *oldSel = [self selectedViewController];
	BOOL onScreen = [self isViewLoaded] && [self macbox_isAppeared];
	for (UIViewController *vc in _vcs) if (![vcs containsObject:vc]) {
		if (vc == oldSel && onScreen) [vc beginAppearanceTransition:NO animated:NO];
		[vc willMoveToParentViewController:nil];
		if ([vc isViewLoaded] && [[vc view] superview] == [self viewIfLoaded]) [[vc view] removeFromSuperview];
		[vc removeFromParentViewController];
		if (vc == oldSel && onScreen) [vc endAppearanceTransition];
	}
	NSArray *before = _vcs;
	_vcs = [vcs copy];
	for (UIViewController *vc in _vcs) if (![before containsObject:vc]) { [self addChildViewController:vc]; [vc didMoveToParentViewController:self]; }
	NSMutableArray *items = [NSMutableArray array];
	for (UIViewController *vc in _vcs) [items addObject:[vc tabBarItem]];
	[_bar setItems:items];
	NSUInteger keep = oldSel ? [_vcs indexOfObjectIdenticalTo:oldSel] : NSNotFound;
	NSUInteger prev = _selected;
	_selected = NSNotFound;
	if ([_vcs count]) [self macbox_select:keep != NSNotFound ? keep : (prev < [_vcs count] ? prev : 0) notify:NO];
}
- (UIViewController *)selectedViewController { return _selected < [_vcs count] ? _vcs[_selected] : nil; }
- (void)setSelectedViewController:(UIViewController *)vc
{
	NSUInteger i = [_vcs indexOfObjectIdenticalTo:vc];
	if (i == NSNotFound) { [NSException raise:NSInvalidArgumentException format:@"-[UITabBarController setSelectedViewController:] only a view controller in the tab bar controller's list of view controllers can be selected."]; return; }
	[self macbox_select:i notify:NO];
}
- (NSUInteger)selectedIndex { return _selected; }
- (void)setSelectedIndex:(NSUInteger)i { if (i < [_vcs count]) [self macbox_select:i notify:NO]; }
- (NSArray *)macbox_appearanceChildren { UIViewController *s = [self selectedViewController]; return s ? @[s] : @[]; }

// Exactly the selected controller's view under the bar.
- (void)macbox_install
{
	if (![self isViewLoaded]) return;
	UIView *root = [self view];
	UIViewController *sel = [self selectedViewController];
	for (UIViewController *vc in _vcs) if (vc != sel && [vc isViewLoaded] && [[vc view] superview] == root) [[vc view] removeFromSuperview];
	if (sel) {
		UIView *v = [sel view];
		if ([v superview] != root) {
			[v setAutoresizingMask:NSViewWidthSizable | NSViewHeightSizable];
			[root addSubview:v positioned:NSWindowBelow relativeTo:_bar];
			UIWindow *w = MBWindowOf(root);
			if (w) [v attachToWindow:w];
		}
	}
	[self macbox_layout];
}
- (BOOL)macbox_barHidden
{
	UIViewController *sel = [self selectedViewController];
	if ([sel isKindOfClass:[UINavigationController class]]) {
		NSArray *stack = [(UINavigationController *)sel viewControllers];
		for (NSUInteger i = 1; i < [stack count]; i++) if ([stack[i] hidesBottomBarWhenPushed]) return YES;
	}
	return NO;
}
- (void)macbox_layout
{
	if (![self isViewLoaded]) return;
	UIView *root = [self view];
	NSRect b = [root bounds];
	BOOL hidden = [self macbox_barHidden];
	CGFloat barH = 49 + MBSafeAreaInsets(root).bottom;
	[_bar setHidden:hidden];
	[_bar setFrame:NSMakeRect(0, b.size.height - barH, b.size.width, barH)];
	UIViewController *sel = [self selectedViewController];
	if (sel && [sel isViewLoaded]) [[sel view] setFrame:NSMakeRect(0, 0, b.size.width, hidden ? b.size.height : fmax(0, b.size.height - barH))];
}
- (void)viewDidLayoutSubviews { [super viewDidLayoutSubviews]; }

- (void)macbox_select:(NSUInteger)i notify:(BOOL)notify
{
	UIViewController *old = [self selectedViewController];
	UIViewController *incoming = i < [_vcs count] ? _vcs[i] : nil;
	if (old == incoming && _selected == i) return;
	BOOL onScreen = [self isViewLoaded] && [self macbox_isAppeared];
	if (incoming) (void)[incoming view];
	if (onScreen && old) [old beginAppearanceTransition:NO animated:NO];
	if (onScreen && incoming) [incoming beginAppearanceTransition:YES animated:NO];
	_selected = i;
	[_bar setSelectedItem:[incoming tabBarItem]];
	[self macbox_install];
	if (onScreen) MacboxUIKitUpdateNow([self view]); else MacboxUIKitScheduleUpdate();
	if (onScreen && old) [old endAppearanceTransition];
	if (onScreen && incoming) [incoming endAppearanceTransition];
	if (MBTabTrace()) fprintf(stderr, "[uikit-tabbar] selected %lu %s\n", (unsigned long)i, incoming ? object_getClassName(incoming) : "-");
	if (notify) {
		id<UITabBarControllerDelegate> d = _delegate;
		if ([d respondsToSelector:@selector(tabBarController:didSelectViewController:)]) [d tabBarController:self didSelectViewController:incoming];
	}
}
- (void)tabBar:(UITabBar *)tabBar didSelectItem:(UITabBarItem *)item
{
	NSUInteger i = NSNotFound;
	for (NSUInteger k = 0; k < [_vcs count]; k++) if ([_vcs[k] tabBarItem] == item) { i = k; break; }
	if (i == NSNotFound) return;
	UIViewController *vc = _vcs[i];
	id<UITabBarControllerDelegate> d = _delegate;
	if ([d respondsToSelector:@selector(tabBarController:shouldSelectViewController:)] && ![d tabBarController:self shouldSelectViewController:vc]) return;
	if (i == _selected) {
		// tapping the selected tab again returns its navigation stack to the root
		if ([vc isKindOfClass:[UINavigationController class]]) [(UINavigationController *)vc popToRootViewControllerAnimated:YES];
		if ([d respondsToSelector:@selector(tabBarController:didSelectViewController:)]) [d tabBarController:self didSelectViewController:vc];
		return;
	}
	[self macbox_select:i notify:YES];
}
@end

// ---------------------------------------------------------------------------------------------
@implementation UIViewController (UITabBarControllerItem)
- (UITabBarItem *)tabBarItem
{
	UITabBarItem *it = objc_getAssociatedObject(self, &kTabItemKey);
	BOOL explicit = [objc_getAssociatedObject(self, &kTabItemExplicitKey) boolValue];
	if (!explicit && [self isKindOfClass:[UINavigationController class]]) {
		// a navigation controller shows its root controller's item when it has none of its own
		UIViewController *root = [[(UINavigationController *)self viewControllers] firstObject];
		if (root && [objc_getAssociatedObject(root, &kTabItemExplicitKey) boolValue]) return [root tabBarItem];
	}
	if (it == nil) {
		it = [[UITabBarItem alloc] initWithTitle:nil image:nil tag:0];
		objc_setAssociatedObject(self, &kTabItemKey, it, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
	}
	return it;
}
- (void)setTabBarItem:(UITabBarItem *)item
{
	objc_setAssociatedObject(self, &kTabItemKey, item, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
	objc_setAssociatedObject(self, &kTabItemExplicitKey, @(item != nil), OBJC_ASSOCIATION_RETAIN_NONATOMIC);
	UITabBarController *tbc = [self tabBarController];
	if (tbc) {
		NSMutableArray *items = [NSMutableArray array];
		for (UIViewController *vc in [tbc viewControllers]) [items addObject:[vc tabBarItem]];
		UITabBarItem *sel = [[tbc selectedViewController] tabBarItem];
		[[tbc tabBar] setItems:items];
		[[tbc tabBar] setSelectedItem:sel];
	}
}
- (UITabBarController *)tabBarController
{
	for (UIViewController *p = [self parentViewController]; p != nil; p = [p parentViewController])
		if ([p isKindOfClass:[UITabBarController class]]) return (UITabBarController *)p;
	return nil;
}
@end
