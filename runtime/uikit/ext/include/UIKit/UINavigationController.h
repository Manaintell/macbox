// macbox runtime/uikit extension: UINavigationController, UINavigationBar, UINavigationItem,
// UIBarItem and UIBarButtonItem (absent from Darling UIKit at 0f49f030). Declarations follow
// Apple's public UIKit documentation; implemented in ext/MacboxUIKitNavigation.m.
// Animated push and pop slide (0.35 s; MacboxUIKitAnimation.m), otherwise they are immediate; the
// appearance callbacks run in UIKit's order: viewWillDisappear(old), viewWillAppear(new), then
// (after the slide) viewDidDisappear(old), viewDidAppear(new). The bar sits below the status bar.
#pragma once
#import <UIKit/MacboxUIKitAdditions.h>
#import <UIKit/UIImage.h>

NS_ASSUME_NONNULL_BEGIN

typedef NS_ENUM(NSInteger, UIBarButtonItemStyle) {
    UIBarButtonItemStylePlain,
    UIBarButtonItemStyleBordered,
    UIBarButtonItemStyleDone,
};

typedef NS_ENUM(NSInteger, UIBarButtonSystemItem) {
    UIBarButtonSystemItemDone,
    UIBarButtonSystemItemCancel,
    UIBarButtonSystemItemEdit,
    UIBarButtonSystemItemSave,
    UIBarButtonSystemItemAdd,
    UIBarButtonSystemItemFlexibleSpace,
    UIBarButtonSystemItemFixedSpace,
    UIBarButtonSystemItemCompose,
    UIBarButtonSystemItemReply,
    UIBarButtonSystemItemAction,
    UIBarButtonSystemItemOrganize,
    UIBarButtonSystemItemBookmarks,
    UIBarButtonSystemItemSearch,
    UIBarButtonSystemItemRefresh,
    UIBarButtonSystemItemStop,
    UIBarButtonSystemItemCamera,
    UIBarButtonSystemItemTrash,
    UIBarButtonSystemItemPlay,
    UIBarButtonSystemItemPause,
    UIBarButtonSystemItemRewind,
    UIBarButtonSystemItemFastForward,
    UIBarButtonSystemItemUndo,
    UIBarButtonSystemItemRedo,
    UIBarButtonSystemItemPageCurl,
    UIBarButtonSystemItemClose,
};

typedef NS_ENUM(NSInteger, UINavigationItemLargeTitleDisplayMode) {
    UINavigationItemLargeTitleDisplayModeAutomatic,
    UINavigationItemLargeTitleDisplayModeAlways,
    UINavigationItemLargeTitleDisplayModeNever,
};

typedef NS_ENUM(NSInteger, UINavigationControllerOperation) {
    UINavigationControllerOperationNone,
    UINavigationControllerOperationPush,
    UINavigationControllerOperationPop,
};

@interface UIBarItem : NSObject
@property (nonatomic, getter=isEnabled) BOOL enabled;
@property (nonatomic, copy, nullable) NSString *title;
@property (nonatomic, strong, nullable) UIImage *image;
@property (nonatomic) NSInteger tag;
@end

@interface UIBarButtonItem : UIBarItem
- (instancetype)init;
- (instancetype)initWithTitle:(nullable NSString *)title style:(UIBarButtonItemStyle)style target:(nullable id)target action:(nullable SEL)action;
- (instancetype)initWithImage:(nullable UIImage *)image style:(UIBarButtonItemStyle)style target:(nullable id)target action:(nullable SEL)action;
- (instancetype)initWithBarButtonSystemItem:(UIBarButtonSystemItem)systemItem target:(nullable id)target action:(nullable SEL)action;
- (instancetype)initWithCustomView:(UIView *)customView;
+ (instancetype)flexibleSpaceItem;
+ (instancetype)fixedSpaceItemOfWidth:(CGFloat)width;
@property (nonatomic) UIBarButtonItemStyle style;
@property (nonatomic) CGFloat width;
@property (nonatomic, strong, nullable) __kindof UIView *customView;
@property (nonatomic, weak, nullable) id target;
@property (nonatomic, nullable) SEL action;
@property (nonatomic, strong, nullable) UIColor *tintColor;
@property (nonatomic, readonly) BOOL macbox_isSystemItem;
@property (nonatomic, readonly) UIBarButtonSystemItem macbox_systemItem;
@end

@interface UINavigationItem : NSObject
- (instancetype)initWithTitle:(NSString *)title;
@property (nonatomic, copy, nullable) NSString *title;
@property (nonatomic, strong, nullable) UIView *titleView;
@property (nonatomic, copy, nullable) NSString *prompt;
@property (nonatomic, strong, nullable) UIBarButtonItem *backBarButtonItem;
@property (nonatomic, copy, nullable) NSString *backButtonTitle;
@property (nonatomic) BOOL hidesBackButton;
- (void)setHidesBackButton:(BOOL)hidesBackButton animated:(BOOL)animated;
@property (nonatomic, copy, nullable) NSArray<UIBarButtonItem *> *leftBarButtonItems;
@property (nonatomic, copy, nullable) NSArray<UIBarButtonItem *> *rightBarButtonItems;
- (void)setLeftBarButtonItems:(nullable NSArray<UIBarButtonItem *> *)items animated:(BOOL)animated;
- (void)setRightBarButtonItems:(nullable NSArray<UIBarButtonItem *> *)items animated:(BOOL)animated;
@property (nonatomic) BOOL leftItemsSupplementBackButton;
@property (nonatomic, strong, nullable) UIBarButtonItem *leftBarButtonItem;
@property (nonatomic, strong, nullable) UIBarButtonItem *rightBarButtonItem;
- (void)setLeftBarButtonItem:(nullable UIBarButtonItem *)item animated:(BOOL)animated;
- (void)setRightBarButtonItem:(nullable UIBarButtonItem *)item animated:(BOOL)animated;
@property (nonatomic) UINavigationItemLargeTitleDisplayMode largeTitleDisplayMode;
@property (nonatomic, strong, nullable) id searchController;
@property (nonatomic) BOOL hidesSearchBarWhenScrolling;
@end

@class UINavigationBar;
@protocol UINavigationBarDelegate <NSObject>
@optional
- (BOOL)navigationBar:(UINavigationBar *)navigationBar shouldPopItem:(UINavigationItem *)item;
- (void)navigationBar:(UINavigationBar *)navigationBar didPopItem:(UINavigationItem *)item;
@end

// A 44-point bar: back button (chevron + previous title), centred title (or titleView), left and
// right bar button items. Items are pushed and popped by the owning UINavigationController.
@interface UINavigationBar : UIView
@property (nonatomic, readonly, copy, nullable) NSArray<UINavigationItem *> *items;
@property (nonatomic, readonly, strong, nullable) UINavigationItem *topItem;
@property (nonatomic, readonly, strong, nullable) UINavigationItem *backItem;
- (void)setItems:(nullable NSArray<UINavigationItem *> *)items animated:(BOOL)animated;
- (void)pushNavigationItem:(UINavigationItem *)item animated:(BOOL)animated;
- (nullable UINavigationItem *)popNavigationItemAnimated:(BOOL)animated;
@property (nonatomic, weak, nullable) id<UINavigationBarDelegate> delegate;
@property (nonatomic, strong, nullable) UIColor *barTintColor;
@property (nonatomic, copy, nullable) NSDictionary<NSString *, id> *titleTextAttributes;
@property (nonatomic, copy, nullable) NSDictionary<NSString *, id> *largeTitleTextAttributes;
@property (nonatomic) BOOL prefersLargeTitles;
@property (nonatomic, getter=isTranslucent) BOOL translucent;
@property (nonatomic) NSInteger barStyle;
@end

@class UINavigationController;
@protocol UINavigationControllerDelegate <NSObject>
@optional
- (void)navigationController:(UINavigationController *)navigationController willShowViewController:(UIViewController *)viewController animated:(BOOL)animated;
- (void)navigationController:(UINavigationController *)navigationController didShowViewController:(UIViewController *)viewController animated:(BOOL)animated;
@end

@interface UINavigationController : UIViewController
- (instancetype)initWithRootViewController:(UIViewController *)rootViewController;
- (instancetype)initWithNavigationBarClass:(nullable Class)navigationBarClass toolbarClass:(nullable Class)toolbarClass;
- (void)pushViewController:(UIViewController *)viewController animated:(BOOL)animated;
- (nullable UIViewController *)popViewControllerAnimated:(BOOL)animated;
- (nullable NSArray<__kindof UIViewController *> *)popToViewController:(UIViewController *)viewController animated:(BOOL)animated;
- (nullable NSArray<__kindof UIViewController *> *)popToRootViewControllerAnimated:(BOOL)animated;
@property (nonatomic, readonly, strong, nullable) UIViewController *topViewController;
@property (nonatomic, readonly, strong, nullable) UIViewController *visibleViewController;
@property (nonatomic, copy) NSArray<__kindof UIViewController *> *viewControllers;
- (void)setViewControllers:(NSArray<UIViewController *> *)viewControllers animated:(BOOL)animated;
@property (nonatomic, getter=isNavigationBarHidden) BOOL navigationBarHidden;
- (void)setNavigationBarHidden:(BOOL)hidden animated:(BOOL)animated;
@property (nonatomic, readonly) UINavigationBar *navigationBar;
@property (nonatomic, getter=isToolbarHidden) BOOL toolbarHidden;
- (void)setToolbarHidden:(BOOL)hidden animated:(BOOL)animated;
@property (nonatomic, weak, nullable) id<UINavigationControllerDelegate> delegate;
@property (nonatomic, readonly, nullable) id interactivePopGestureRecognizer;
@property (nonatomic) BOOL hidesBarsOnSwipe;
@end

NS_ASSUME_NONNULL_END
