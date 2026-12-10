// MacboxUIKitViewController.m - compiled INTO UIKit.framework by runtime/uikit/build-uikit.sh.
//
// UIViewController lifecycle, containment and presentation for Darling's UIKit (0f49f030), whose
// UIViewController only loads its view. Clean-room, from Apple's public UIKit documentation:
//   - the appearance callbacks viewWillAppear: / viewDidAppear: / viewWillDisappear: /
//     viewDidDisappear: are driven by UIWindow (root controller shown), UINavigationController
//     (push/pop, MacboxUIKitNavigation.m) and presentation, through the public
//     beginAppearanceTransition:animated: / endAppearanceTransition pair, which forwards to the
//     controller's visible children (shouldAutomaticallyForwardAppearanceMethods);
//   - viewWillLayoutSubviews / viewDidLayoutSubviews around the root view's layoutSubviews
//     (MacboxUIKitView.m);
//   - presentViewController:animated:completion: shows the presented view inside the presenting
//     window, over its content (one X window: the focus helper, xdotool and screenshots see it);
//     UIAlertController is drawn as an alert box or action sheet with its actions and text fields.
// MACBOX_UIKIT_TRACE=lifecycle prints every callback as "[uikit-lifecycle] Class callback".
#import "MacboxUIKitInternal.h"
#import <UIKit/UINavigationController.h>
#import <UIKit/UITextField.h>
#import <UIKit/UINib.h>
#import "UIKitPrivate.h"

@interface MBVCState : NSObject {
@public
	int appear; // 0 disappeared, 1 appearing, 2 appeared, 3 disappearing
	__weak UIViewController *parent;
	NSMutableArray *children;
	UIViewController *presented;
	__weak UIViewController *presenting;
	UIView *presentationView;
	UINavigationItem *navItem;
	UIBarButtonItem *editItem;
	BOOL editing, movingTo, movingFrom, beingPresented, beingDismissed, hidesBottomBar, modalInPresentation;
	NSInteger style, transition, overrideStyle;
	CGSize preferredSize;
	UIEdgeInsets additional;
	UIRectEdge edges;
}
@end
@implementation MBVCState
- (instancetype)init { self = [super init]; if (self) { children = [NSMutableArray array]; style = UIModalPresentationAutomatic; edges = UIRectEdgeAll; } return self; }
@end

static char kVCStateKey;
static MBVCState *MBVC(UIViewController *vc)
{
	MBVCState *s = objc_getAssociatedObject(vc, &kVCStateKey);
	if (s == nil) { s = [MBVCState new]; objc_setAssociatedObject(vc, &kVCStateKey, s, OBJC_ASSOCIATION_RETAIN_NONATOMIC); }
	return s;
}

static void MBLife(UIViewController *vc, const char *what, BOOL animated)
{
	if (MacboxUIKitTrace("lifecycle")) fprintf(stderr, "[uikit-lifecycle] %s %s\n", object_getClassName(vc), what);
}

@interface UINavigationItem (MacboxPrivate)
@property (nonatomic, weak) UIViewController *macbox_viewController;
@end
@interface UINavigationController (MacboxPrivate)
- (void)macbox_refreshBar;
@end

static IMP gOrigView, gOrigSetTitle;

@implementation UIViewController (MacboxAdditions)

+ (void)load
{
	gOrigView = MBSwizzle(self, @selector(view), imp_implementationWithBlock(^UIView *(UIViewController *vc) {
		UIView *v = ((UIView *(*)(id, SEL))gOrigView)(vc, @selector(view));
		MBViewState *s = v ? MBState(v) : nil;
		if (s && s->owner != vc) s->owner = vc;
		return v;
	}));
	gOrigSetTitle = MBSwizzle(self, @selector(setTitle:), imp_implementationWithBlock(^(UIViewController *vc, NSString *t) {
		((void (*)(id, SEL, id))gOrigSetTitle)(vc, @selector(setTitle:), t);
		[[vc navigationController] macbox_refreshBar];
	}));
}

// --- lifecycle --------------------------------------------------------------------------------
- (void)viewWillAppear:(BOOL)animated { [self viewWillAppear]; }
- (void)viewDidAppear:(BOOL)animated { [self viewDidAppear]; }
- (void)viewWillDisappear:(BOOL)animated {}
- (void)viewDidDisappear:(BOOL)animated {}
- (void)viewWillLayoutSubviews {}
- (void)viewDidLayoutSubviews {}
- (BOOL)shouldAutomaticallyForwardAppearanceMethods { return YES; }
- (UIView *)viewIfLoaded { return [self isViewLoaded] ? [self view] : nil; }
- (void)loadViewIfNeeded { (void)[self view]; }

// The children that are on screen with this controller (containers override).
- (NSArray *)macbox_appearanceChildren
{
	NSMutableArray *a = [NSMutableArray array];
	if (![self isViewLoaded]) return a;
	for (UIViewController *c in MBVC(self)->children)
		if ([c isViewLoaded] && [[c view] isDescendantOf:[self view]] && ![[c view] isHidden]) [a addObject:c];
	return a;
}

- (void)beginAppearanceTransition:(BOOL)appearing animated:(BOOL)animated
{
	MBVCState *s = MBVC(self);
	if (appearing) {
		if (s->appear == 1 || s->appear == 2) return;
		(void)[self view];
		s->appear = 1;
		MBLife(self, "viewWillAppear", animated);
		[self viewWillAppear:animated];
	} else {
		if (s->appear == 0 || s->appear == 3) return;
		s->appear = 3;
		MBLife(self, "viewWillDisappear", animated);
		[self viewWillDisappear:animated];
	}
	if ([self shouldAutomaticallyForwardAppearanceMethods])
		for (UIViewController *c in [self macbox_appearanceChildren]) [c beginAppearanceTransition:appearing animated:animated];
}

- (void)endAppearanceTransition
{
	MBVCState *s = MBVC(self);
	NSArray *kids = [self shouldAutomaticallyForwardAppearanceMethods] ? [self macbox_appearanceChildren] : @[];
	if (s->appear == 1) {
		s->appear = 2;
		MBLife(self, "viewDidAppear", NO);
		[self viewDidAppear:NO];
	} else if (s->appear == 3) {
		s->appear = 0;
		MBLife(self, "viewDidDisappear", NO);
		[self viewDidDisappear:NO];
	} else return;
	for (UIViewController *c in kids) [c endAppearanceTransition];
	s->movingTo = s->movingFrom = NO;
}
- (BOOL)macbox_isAppeared { int a = MBVC(self)->appear; return a == 1 || a == 2; }
- (void)macbox_setMovingTo:(BOOL)to from:(BOOL)from { MBVCState *s = MBVC(self); s->movingTo = to; s->movingFrom = from; }

// --- containment ------------------------------------------------------------------------------
- (UIViewController *)parentViewController { return MBVC(self)->parent; }
- (NSArray *)childViewControllers { return [MBVC(self)->children copy]; }
- (void)addChildViewController:(UIViewController *)child
{
	if (child == nil || MBVC(child)->parent == self) return;
	if (MBVC(child)->parent != nil) [child removeFromParentViewController];
	[child willMoveToParentViewController:self];
	[MBVC(self)->children addObject:child];
	MBVC(child)->parent = self;
}
- (void)removeFromParentViewController
{
	UIViewController *p = MBVC(self)->parent;
	if (p == nil) return;
	[MBVC(p)->children removeObjectIdenticalTo:self];
	MBVC(self)->parent = nil;
	[self didMoveToParentViewController:nil];
}
- (void)willMoveToParentViewController:(UIViewController *)parent {}
- (void)didMoveToParentViewController:(UIViewController *)parent {}
- (BOOL)isMovingToParentViewController { return MBVC(self)->movingTo; }
- (BOOL)isMovingFromParentViewController { return MBVC(self)->movingFrom; }

// --- navigation -------------------------------------------------------------------------------
- (UINavigationItem *)navigationItem
{
	MBVCState *s = MBVC(self);
	if (s->navItem == nil) {
		s->navItem = [[UINavigationItem alloc] init];
		s->navItem.macbox_viewController = self;
	}
	return s->navItem;
}
- (UINavigationController *)navigationController
{
	for (UIViewController *p = MBVC(self)->parent; p != nil; p = MBVC(p)->parent)
		if ([p isKindOfClass:[UINavigationController class]]) return (UINavigationController *)p;
	return nil;
}
- (BOOL)hidesBottomBarWhenPushed { return MBVC(self)->hidesBottomBar; }
- (void)setHidesBottomBarWhenPushed:(BOOL)v { MBVC(self)->hidesBottomBar = v; }
- (UIRectEdge)edgesForExtendedLayout { return MBVC(self)->edges; }
- (void)setEdgesForExtendedLayout:(UIRectEdge)e { MBVC(self)->edges = e; }

// --- editing ----------------------------------------------------------------------------------
- (BOOL)isEditing { return MBVC(self)->editing; }
- (void)setEditing:(BOOL)editing { [self setEditing:editing animated:NO]; }
- (void)setEditing:(BOOL)editing animated:(BOOL)animated
{
	MBVCState *s = MBVC(self);
	s->editing = editing;
	if (s->editItem) {
		s->editItem.title = editing ? @"Done" : @"Edit";
		s->editItem.style = editing ? UIBarButtonItemStyleDone : UIBarButtonItemStylePlain;
	}
	[[self navigationController] macbox_refreshBar];
}
- (void)macbox_toggleEditing:(id)sender { [self setEditing:![self isEditing] animated:YES]; }
- (UIBarButtonItem *)editButtonItem
{
	MBVCState *s = MBVC(self);
	if (s->editItem == nil) {
		s->editItem = [[UIBarButtonItem alloc] initWithTitle:s->editing ? @"Done" : @"Edit"
		                                               style:s->editing ? UIBarButtonItemStyleDone : UIBarButtonItemStylePlain
		                                              target:self action:@selector(macbox_toggleEditing:)];
	}
	return s->editItem;
}

// --- misc -------------------------------------------------------------------------------------
- (CGSize)preferredContentSize { return MBVC(self)->preferredSize; }
- (void)setPreferredContentSize:(CGSize)s { MBVC(self)->preferredSize = s; }
- (UIEdgeInsets)additionalSafeAreaInsets { return MBVC(self)->additional; }
- (void)setAdditionalSafeAreaInsets:(UIEdgeInsets)i { MBVC(self)->additional = i; }
- (UIStatusBarStyle)preferredStatusBarStyle { return UIStatusBarStyleDefault; }
- (void)setNeedsStatusBarAppearanceUpdate {}
- (UIUserInterfaceStyle)overrideUserInterfaceStyle { return (UIUserInterfaceStyle)MBVC(self)->overrideStyle; }
- (void)setOverrideUserInterfaceStyle:(UIUserInterfaceStyle)s { MBVC(self)->overrideStyle = s; }
- (UIModalPresentationStyle)modalPresentationStyle { return (UIModalPresentationStyle)MBVC(self)->style; }
- (void)setModalPresentationStyle:(UIModalPresentationStyle)s { MBVC(self)->style = s; }
- (UIModalTransitionStyle)modalTransitionStyle { return (UIModalTransitionStyle)MBVC(self)->transition; }
- (void)setModalTransitionStyle:(UIModalTransitionStyle)s { MBVC(self)->transition = s; }
- (BOOL)isModalInPresentation { return MBVC(self)->modalInPresentation; }
- (void)setModalInPresentation:(BOOL)v { MBVC(self)->modalInPresentation = v; }

// --- presentation -----------------------------------------------------------------------------
- (UIViewController *)presentedViewController
{
	for (UIViewController *c = self; c != nil; c = MBVC(c)->parent) if (MBVC(c)->presented) return MBVC(c)->presented;
	return nil;
}
- (UIViewController *)presentingViewController
{
	for (UIViewController *c = self; c != nil; c = MBVC(c)->parent) if (MBVC(c)->presenting) return MBVC(c)->presenting;
	return nil;
}
- (BOOL)isBeingPresented { return MBVC(self)->beingPresented; }
- (BOOL)isBeingDismissed { return MBVC(self)->beingDismissed; }

// The controller that presents: the root of this controller's container chain.
static UIViewController *MBPresentationContext(UIViewController *vc)
{
	UIViewController *c = vc;
	while (MBVC(c)->parent != nil) c = MBVC(c)->parent;
	return c;
}

- (void)presentViewController:(UIViewController *)vc animated:(BOOL)animated completion:(void (^)(void))completion
{
	UIViewController *host = MBPresentationContext(self);
	if (MBVC(host)->presented != nil) {
		fprintf(stderr, "[macbox-uikit] Warning: attempt to present %s on %s which is already presenting\n", object_getClassName(vc), object_getClassName(host));
		return;
	}
	if ([vc isKindOfClass:[UIAlertController class]]) { MBPresentAlert(host, (UIAlertController *)vc, completion); return; }
	UIWindow *win = MBWindowOf([host view]) ?: [[UIApplication sharedApplication] keyWindow];
	if (win == nil) return;
	MBVCState *ps = MBVC(vc);
	ps->presenting = host;
	MBVC(host)->presented = vc;
	ps->beingPresented = YES;
	UIModalPresentationStyle st = [vc modalPresentationStyle];
	BOOL full = st == UIModalPresentationFullScreen || st == UIModalPresentationOverFullScreen;
	NSRect wb = [win bounds];
	UIView *container = [[UIView alloc] initWithFrame:wb];
	[container setAutoresizingMask:NSViewWidthSizable | NSViewHeightSizable];
	if (!full) [container setBackgroundColor:[UIColor colorWithWhite:0 alpha:0.4]];
	ps->presentationView = container;
	UIView *v = [vc view];
	CGFloat safeTop = MBSafeAreaInsets(win).top;
	CGFloat top = full ? 0 : (safeTop > 0 ? safeTop + 10 : 36); // a sheet leaves the presenter visible at the top
	[v setFrame:NSMakeRect(0, top, wb.size.width, wb.size.height - top)];
	[v setAutoresizingMask:NSViewWidthSizable | NSViewHeightSizable];
	if (full && st == UIModalPresentationFullScreen) [host beginAppearanceTransition:NO animated:animated];
	[vc beginAppearanceTransition:YES animated:animated];
	[container addSubview:v];
	[win addSubview:container];
	MacboxUIKitUpdateNow(win);
	void (^finish)(void) = ^{
		[vc endAppearanceTransition];
		if (full && st == UIModalPresentationFullScreen) [host endAppearanceTransition];
		ps->beingPresented = NO;
		if (completion) completion();
	};
	if (animated && MBAnimationsAllowed()) {
		// slide up from the bottom edge while the dimming fades in (UIKit's cover-vertical)
		NSRect final = [v frame];
		UIColor *dim = [container backgroundColor];
		[UIView performWithoutAnimation:^{
			[v setFrame:NSOffsetRect(final, 0, wb.size.height - final.origin.y)];
			if (dim) [container setBackgroundColor:[UIColor colorWithWhite:0 alpha:0]];
		}];
		[UIView animateWithDuration:0.4 delay:0 options:UIViewAnimationOptionCurveEaseOut animations:^{
			[v setFrame:final];
			if (dim) [container setBackgroundColor:dim];
		} completion:^(BOOL finished) { finish(); }];
		return;
	}
	ps->beingPresented = NO;
	[vc endAppearanceTransition];
	if (full && st == UIModalPresentationFullScreen) [host endAppearanceTransition];
	if (completion) MacboxUIKitRunSoon(completion);
}

- (void)dismissViewControllerAnimated:(BOOL)animated completion:(void (^)(void))completion
{
	UIViewController *ctx = MBPresentationContext(self);
	UIViewController *presented = MBVC(ctx)->presented;
	UIViewController *host = ctx;
	if (presented == nil && MBVC(ctx)->presenting != nil) { presented = ctx; host = MBVC(ctx)->presenting; }
	if (presented == nil) { if (completion) MacboxUIKitRunSoon(completion); return; }
	if (MBVC(presented)->presented != nil) [presented dismissViewControllerAnimated:NO completion:nil];
	MBVCState *ps = MBVC(presented);
	ps->beingDismissed = YES;
	UIModalPresentationStyle st = [presented modalPresentationStyle];
	BOOL appearHost = st == UIModalPresentationFullScreen && ![presented isKindOfClass:[UIAlertController class]];
	[presented beginAppearanceTransition:NO animated:animated];
	if (appearHost) [host beginAppearanceTransition:YES animated:animated];
	UIView *container = ps->presentationView;
	void (^finish)(BOOL) = ^(BOOL deferred) {
		UIWindow *win = MBWindowOf(container);
		[container removeFromSuperview];
		if (ps->presentationView == container) ps->presentationView = nil;
		if (MBVC(host)->presented == presented) MBVC(host)->presented = nil;
		ps->presenting = nil;
		if (win) MacboxUIKitUpdateNow(win);
		[presented endAppearanceTransition];
		if (appearHost) [host endAppearanceTransition];
		ps->beingDismissed = NO;
		if (completion) { if (deferred) completion(); else MacboxUIKitRunSoon(completion); }
	};
	UIView *v = [presented isViewLoaded] ? [presented view] : nil;
	if (animated && MBAnimationsAllowed() && v && [v superview] == container && ![presented isKindOfClass:[UIAlertController class]]) {
		NSRect f = [v frame], wb = [container bounds];
		BOOL dim = [container backgroundColor] != nil;
		[UIView animateWithDuration:0.35 delay:0 options:UIViewAnimationOptionCurveEaseIn animations:^{
			[v setFrame:NSOffsetRect(f, 0, wb.size.height - f.origin.y)];
			if (dim) [container setBackgroundColor:[UIColor colorWithWhite:0 alpha:0]];
		} completion:^(BOOL finished) { finish(YES); }];
		return;
	}
	finish(NO);
}

- (void)showViewController:(UIViewController *)vc sender:(id)sender
{
	UINavigationController *nav = [self isKindOfClass:[UINavigationController class]] ? (UINavigationController *)self : [self navigationController];
	if (nav) [nav pushViewController:vc animated:YES];
	else [self presentViewController:vc animated:YES completion:nil];
}

@end

// ---------------------------------------------------------------------------------------------
// UIWindow: the root controller appears when the window is shown, and a replaced root controller
// disappears; the root view follows the window size.
static IMP gOrigMakeKeyAndVisible, gOrigSetRoot;
@interface MBWindowHooks : NSObject
@end
@implementation MBWindowHooks
+ (void)load
{
	gOrigMakeKeyAndVisible = MBSwizzle([UIWindow class], @selector(makeKeyAndVisible), imp_implementationWithBlock(^(UIWindow *w) {
		((void (*)(id, SEL))gOrigMakeKeyAndVisible)(w, @selector(makeKeyAndVisible));
		UIViewController *root = [w rootViewController];
		if (root != nil && MBVC(root)->appear == 0) {
			[root beginAppearanceTransition:YES animated:NO];
			MacboxUIKitUpdateNow(w);
			[root endAppearanceTransition];
		} else MacboxUIKitUpdateNow(w);
	}));
	gOrigSetRoot = MBSwizzle([UIWindow class], @selector(setRootViewController:), imp_implementationWithBlock(^(UIWindow *w, UIViewController *vc) {
		UIViewController *old = [w rootViewController];
		if (old == vc) return;
		BOOL visible = [[w window] isVisible];
		if (visible && old) [old beginAppearanceTransition:NO animated:NO];
		((void (*)(id, SEL, id))gOrigSetRoot)(w, @selector(setRootViewController:), vc);
		if (vc) {
			[[vc view] setAutoresizingMask:NSViewWidthSizable | NSViewHeightSizable];
			[[vc view] setNeedsLayout];
		}
		if (visible && vc) [vc beginAppearanceTransition:YES animated:NO];
		if (visible) MacboxUIKitUpdateNow(w); else MacboxUIKitScheduleUpdate();
		if (visible && old) [old endAppearanceTransition];
		if (visible && vc) [vc endAppearanceTransition];
	}));
}
@end

// ---------------------------------------------------------------------------------------------
// UIAlertController additions and presentation.
@interface MBAlertExtra : NSObject {
@public
	NSMutableArray *textFields;
	UIAlertAction *preferred;
}
@end
@implementation MBAlertExtra
@end
static char kAlertKey, kActionDisabledKey;
static MBAlertExtra *MBAlert(UIAlertController *a)
{
	MBAlertExtra *e = objc_getAssociatedObject(a, &kAlertKey);
	if (e == nil) { e = [MBAlertExtra new]; e->textFields = [NSMutableArray array]; objc_setAssociatedObject(a, &kAlertKey, e, OBJC_ASSOCIATION_RETAIN_NONATOMIC); }
	return e;
}

@implementation UIAlertController (MacboxAdditions)
- (void)addTextFieldWithConfigurationHandler:(void (^)(UITextField *))handler
{
	if ([self preferredStyle] != UIAlertControllerStyleAlert)
		[NSException raise:NSInvalidArgumentException format:@"Text fields can only be added to an alert controller of style UIAlertControllerStyleAlert"];
	UITextField *tf = [[UITextField alloc] initWithFrame:CGRectMake(0, 0, 238, 30)];
	[tf setBorderStyle:UITextBorderStyleRoundedRect];
	[tf setFont:[UIFont systemFontOfSize:13]];
	[MBAlert(self)->textFields addObject:tf];
	if (handler) handler(tf);
}
- (NSArray *)textFields { NSArray *a = MBAlert(self)->textFields; return [a count] ? [a copy] : nil; }
- (UIAlertAction *)preferredAction { return MBAlert(self)->preferred; }
- (void)setPreferredAction:(UIAlertAction *)a { MBAlert(self)->preferred = a; }
@end

@implementation UIAlertAction (MacboxAdditions)
- (BOOL)isEnabled { return ![objc_getAssociatedObject(self, &kActionDisabledKey) boolValue]; }
- (void)setEnabled:(BOOL)e { objc_setAssociatedObject(self, &kActionDisabledKey, @(!e), OBJC_ASSOCIATION_RETAIN_NONATOMIC); }
@end

// One action row of an alert or sheet.
@interface MBAlertButton : UIControl
@property (nonatomic, strong) UIAlertAction *action;
@property (nonatomic) BOOL bold;
@property (nonatomic) BOOL sheet;
@end
@implementation MBAlertButton
- (void)drawRect:(NSRect)r
{
	CGContextRef c = UIGraphicsGetCurrentContext();
	NSRect b = [self bounds];
	if ([self isHighlighted]) { MBSetFill(c, [UIColor colorWithWhite:0.85 alpha:1]); CGContextFillRect(c, b); }
	UIAlertAction *a = self.action;
	UIColor *color = ![a isEnabled] ? [UIColor colorWithWhite:0.6 alpha:1] : ([a style] == UIAlertActionStyleDestructive ? [UIColor systemRedColor] : MBTintColor(self));
	UIFont *f = self.bold ? [UIFont boldSystemFontOfSize:self.sheet ? 20 : 17] : [UIFont systemFontOfSize:self.sheet ? 20 : 17];
	NSString *t = MBTruncate([a title] ?: @"", f, b.size.width - 16);
	CGSize s = MBTextSize(t, f);
	MBDrawText(t, f, color, CGPointMake(floor((b.size.width - s.width) / 2), floor((b.size.height - s.height) / 2)));
}
@end

// The alert box (or sheet), centred over a dimmed window.
@interface MBAlertView : UIView
@property (nonatomic, weak) UIAlertController *alert;
@property (nonatomic) CGRect box;          // alert box / sheet group, in this view
@property (nonatomic) CGRect cancelBox;    // sheet only
@property (nonatomic, strong) NSArray *separators; // NSValue rects
@end
@implementation MBAlertView
- (void)drawRect:(NSRect)r
{
	CGContextRef c = UIGraphicsGetCurrentContext();
	MBSetFill(c, [UIColor colorWithWhite:0 alpha:0.4]);
	CGContextFillRect(c, [self bounds]);
	UIColor *panel = [UIColor colorWithWhite:0.97 alpha:1];
	MBFillRoundedRect(c, self.box, 14, panel);
	if (!CGRectIsEmpty(self.cancelBox)) MBFillRoundedRect(c, self.cancelBox, 14, [UIColor whiteColor]);
	MBSetFill(c, [UIColor colorWithWhite:0.78 alpha:1]);
	for (NSValue *v in self.separators) CGContextFillRect(c, [v rectValue]);
	UIAlertController *a = self.alert;
	CGFloat y = self.box.origin.y + 18, w = self.box.size.width - 32;
	UIFont *tf = [UIFont boldSystemFontOfSize:[a preferredStyle] == UIAlertControllerStyleAlert ? 17 : 13];
	UIFont *mf = [UIFont systemFontOfSize:13];
	for (int pass = 0; pass < 2; pass++) {
		NSString *text = pass == 0 ? [a title] : [a message];
		UIFont *f = pass == 0 ? tf : mf;
		UIColor *color = pass == 0 && [a preferredStyle] == UIAlertControllerStyleAlert ? [UIColor blackColor] : [UIColor colorWithWhite:0.45 alpha:1];
		if ([text length] == 0) continue;
		for (NSString *line in [self linesFor:text font:f width:w]) {
			CGSize s = MBTextSize(line, f);
			MBDrawText(line, f, color, CGPointMake(self.box.origin.x + floor((self.box.size.width - s.width) / 2), y));
			y += MBLineHeight(f);
		}
		y += 4;
	}
}
- (NSArray *)linesFor:(NSString *)text font:(UIFont *)f width:(CGFloat)w
{
	UILabel *l = [[UILabel alloc] initWithFrame:CGRectMake(0, 0, w, 1000)];
	[l setFont:f]; [l setNumberOfLines:0]; [l setText:text];
	CGSize s = [l sizeThatFits:CGSizeMake(w, 1000)];
	NSInteger n = (NSInteger)round(s.height / MBLineHeight(f));
	// re-run the wrap through the label's own drawing rules by splitting at the same widths
	NSMutableArray *out = [NSMutableArray array];
	NSMutableString *line = [NSMutableString string];
	for (NSString *word in [text componentsSeparatedByString:@" "]) {
		NSString *cand = [line length] ? [NSString stringWithFormat:@"%@ %@", line, word] : word;
		if ([line length] && MBTextSize(cand, f).width > w) { [out addObject:[line copy]]; [line setString:word]; }
		else [line setString:cand];
	}
	if ([line length]) [out addObject:line];
	(void)n;
	return out;
}
- (CGFloat)textHeight:(CGFloat)w
{
	UIAlertController *a = self.alert;
	CGFloat h = 18;
	UIFont *tf = [UIFont boldSystemFontOfSize:[a preferredStyle] == UIAlertControllerStyleAlert ? 17 : 13];
	if ([[a title] length]) h += [[self linesFor:[a title] font:tf width:w] count] * MBLineHeight(tf) + 4;
	if ([[a message] length]) h += [[self linesFor:[a message] font:[UIFont systemFontOfSize:13] width:w] count] * MBLineHeight([UIFont systemFontOfSize:13]) + 4;
	return h + 10;
}
- (void)tapped:(MBAlertButton *)b
{
	UIAlertController *a = self.alert;
	UIAlertAction *action = b.action;
	if (![action isEnabled]) return;
	if (MacboxUIKitTrace("alert")) fprintf(stderr, "[uikit-alert] action %s\n", [[action title] UTF8String]);
	[[a presentingViewController] dismissViewControllerAnimated:YES completion:nil];
	void (^h)(UIAlertAction *) = action->_uiHandler;
	if (h) h(action);
	MacboxUIKitScheduleUpdate();
}
- (void)layoutForWindowBounds:(NSRect)wb
{
	UIAlertController *a = self.alert;
	NSArray *actions = [a actions];
	NSArray *fields = MBAlert(a)->textFields;
	NSMutableArray *seps = [NSMutableArray array];
	for (NSView *v in [[self subviews] copy]) [v removeFromSuperview];
	BOOL alert = [a preferredStyle] == UIAlertControllerStyleAlert;
	UIAlertAction *cancel = nil;
	NSMutableArray *others = [NSMutableArray array];
	for (UIAlertAction *x in actions) { if ([x style] == UIAlertActionStyleCancel && cancel == nil) cancel = x; else [others addObject:x]; }
	if (alert) {
		CGFloat W = 270, textH = [self textHeight:W - 32];
		CGFloat fieldsH = [fields count] ? [fields count] * 30 + ([fields count] - 1) * 6 + 12 : 0;
		BOOL sideBySide = [actions count] == 2 && [fields count] <= 2;
		CGFloat buttonsH = sideBySide ? 44 : 44 * [actions count];
		CGFloat H = textH + fieldsH + buttonsH;
		CGRect box = CGRectMake(floor((wb.size.width - W) / 2), floor((wb.size.height - H) / 2), W, H);
		self.box = box;
		self.cancelBox = CGRectZero;
		CGFloat y = box.origin.y + textH;
		for (UITextField *tf in fields) {
			[tf setFrame:NSMakeRect(box.origin.x + 16, y, W - 32, 30)];
			[self addSubview:tf];
			y += 36;
		}
		if ([fields count]) y += 6;
		// UIKit order: two actions side by side with cancel on the left; otherwise stacked with cancel last.
		NSMutableArray *ordered = [others mutableCopy];
		if (cancel) { if (sideBySide) [ordered insertObject:cancel atIndex:0]; else [ordered addObject:cancel]; }
		[seps addObject:[NSValue valueWithRect:NSMakeRect(box.origin.x, y, W, 0.5)]];
		for (NSUInteger i = 0; i < [ordered count]; i++) {
			MBAlertButton *b = [[MBAlertButton alloc] initWithFrame:CGRectZero];
			b.action = ordered[i];
			b.bold = ordered[i] == cancel || ordered[i] == MBAlert(a)->preferred;
			if (MBAlert(a)->preferred && ordered[i] == cancel) b.bold = NO;
			if (sideBySide) [b setFrame:NSMakeRect(box.origin.x + i * W / 2, y, W / 2, 44)];
			else { [b setFrame:NSMakeRect(box.origin.x, y + 44 * i, W, 44)]; if (i) [seps addObject:[NSValue valueWithRect:NSMakeRect(box.origin.x, y + 44 * i, W, 0.5)]]; }
			[b addTarget:self action:@selector(tapped:) forControlEvents:UIControlEventTouchUpInside];
			[self addSubview:b];
		}
		if (sideBySide) [seps addObject:[NSValue valueWithRect:NSMakeRect(box.origin.x + W / 2, y, 0.5, 44)]];
	} else {
		CGFloat W = wb.size.width - 16, x = 8;
		CGFloat textH = ([[a title] length] || [[a message] length]) ? [self textHeight:W - 32] : 0;
		CGFloat groupH = textH + 57 * [others count];
		CGFloat cancelH = cancel ? 57 : 0;
		CGFloat bottom = wb.size.height - 8;
		CGRect cancelBox = cancel ? CGRectMake(x, bottom - cancelH, W, cancelH) : CGRectZero;
		CGRect box = CGRectMake(x, bottom - cancelH - (cancel ? 8 : 0) - groupH, W, groupH);
		self.box = box; self.cancelBox = cancelBox;
		CGFloat y = box.origin.y + textH;
		for (NSUInteger i = 0; i < [others count]; i++) {
			if (i || textH > 0) [seps addObject:[NSValue valueWithRect:NSMakeRect(x, y, W, 0.5)]];
			MBAlertButton *b = [[MBAlertButton alloc] initWithFrame:NSMakeRect(x, y, W, 57)];
			b.action = others[i]; b.sheet = YES;
			[b addTarget:self action:@selector(tapped:) forControlEvents:UIControlEventTouchUpInside];
			[self addSubview:b];
			y += 57;
		}
		if (cancel) {
			MBAlertButton *b = [[MBAlertButton alloc] initWithFrame:cancelBox];
			b.action = cancel; b.bold = YES; b.sheet = YES;
			[b addTarget:self action:@selector(tapped:) forControlEvents:UIControlEventTouchUpInside];
			[self addSubview:b];
		}
	}
	self.separators = seps;
}
// A tap outside an action sheet cancels it (UIKit runs the cancel action's handler).
- (void)touchesEnded:(NSSet *)touches withEvent:(UIEvent *)event
{
	UIAlertController *a = self.alert;
	if ([a preferredStyle] != UIAlertControllerStyleActionSheet) return;
	CGPoint p = [[touches anyObject] locationInView:self];
	if (CGRectContainsPoint(self.box, p) || CGRectContainsPoint(self.cancelBox, p)) return;
	for (NSView *v in [self subviews])
		if ([v isKindOfClass:[MBAlertButton class]] && [[(MBAlertButton *)v action] style] == UIAlertActionStyleCancel) { [self tapped:(MBAlertButton *)v]; return; }
}
- (void)touchesBegan:(NSSet *)touches withEvent:(UIEvent *)event {}
- (void)touchesMoved:(NSSet *)touches withEvent:(UIEvent *)event {}
@end

void MBPresentAlert(UIViewController *host, UIAlertController *alert, void (^completion)(void))
{
	UIWindow *win = MBWindowOf([host view]) ?: [[UIApplication sharedApplication] keyWindow];
	if (win == nil) return;
	MBVCState *ps = MBVC(alert);
	ps->presenting = host;
	MBVC(host)->presented = alert;
	ps->beingPresented = YES;
	NSRect wb = [win bounds];
	MBAlertView *av = [[MBAlertView alloc] initWithFrame:wb];
	av.alert = alert;
	[av setAutoresizingMask:NSViewWidthSizable | NSViewHeightSizable];
	[alert setView:av];
	MBSetOwnerViewController(av, alert);
	[av layoutForWindowBounds:wb];
	ps->presentationView = av;
	if (MacboxUIKitTrace("alert")) fprintf(stderr, "[uikit-alert] present \"%s\" %lu actions\n", [[alert title] UTF8String], (unsigned long)[[alert actions] count]);
	[alert beginAppearanceTransition:YES animated:YES];
	[win addSubview:av];
	MacboxUIKitUpdateNow(win);
	[alert endAppearanceTransition];
	ps->beingPresented = NO;
	UITextField *first = [MBAlert(alert)->textFields firstObject];
	if (first) [first becomeFirstResponder];
	[av setNeedsDisplay:YES];
	[[win window] displayIfNeeded];
	if (completion) MacboxUIKitRunSoon(completion);
}
