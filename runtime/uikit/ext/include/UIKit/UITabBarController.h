// macbox runtime/uikit extension: UITabBarController, UITabBar and UITabBarItem (absent from
// Darling UIKit at 0f49f030). Names, enum values and semantics follow Apple's public UIKit
// documentation; implemented in ext/MacboxUIKitTabBar.m.
//   - The bar is 49 points plus the window's bottom safe-area inset, at the bottom; the selected
//     controller's view fills the area above it (the bar is opaque).
//   - Switching tabs sends the appearance callbacks (willDisappear old, willAppear new,
//     didDisappear old, didAppear new), shouldSelect/didSelect to the delegate, and tapping the
//     selected tab again pops its navigation controller to the root, as on iOS.
//   - A navigation controller without its own tabBarItem shows its root controller's.
//   - Up to five items are shown; a "More" tab for further controllers is not implemented.
//   - hidesBottomBarWhenPushed hides the bar while such a controller is on top of the selected
//     navigation stack.
#pragma once
#import <UIKit/MacboxUIKitAdditions.h>
#import <UIKit/UINavigationController.h>

typedef NS_ENUM(NSInteger, UITabBarSystemItem) {
    UITabBarSystemItemMore,
    UITabBarSystemItemFavorites,
    UITabBarSystemItemFeatured,
    UITabBarSystemItemTopRated,
    UITabBarSystemItemRecents,
    UITabBarSystemItemContacts,
    UITabBarSystemItemHistory,
    UITabBarSystemItemBookmarks,
    UITabBarSystemItemSearch,
    UITabBarSystemItemDownloads,
    UITabBarSystemItemMostRecent,
    UITabBarSystemItemMostViewed,
};

typedef NS_ENUM(NSInteger, UITabBarItemPositioning) {
    UITabBarItemPositioningAutomatic,
    UITabBarItemPositioningFill,
    UITabBarItemPositioningCentered,
};

NS_ASSUME_NONNULL_BEGIN

@class UITabBar, UITabBarController;

@interface UITabBarItem : UIBarItem
- (instancetype)initWithTitle:(nullable NSString *)title image:(nullable UIImage *)image tag:(NSInteger)tag;
- (instancetype)initWithTitle:(nullable NSString *)title image:(nullable UIImage *)image selectedImage:(nullable UIImage *)selectedImage;
- (instancetype)initWithTabBarSystemItem:(UITabBarSystemItem)systemItem tag:(NSInteger)tag;
@property (nonatomic, strong, nullable) UIImage *selectedImage;
@property (nonatomic, copy, nullable) NSString *badgeValue;
@property (nonatomic, strong, nullable) UIColor *badgeColor;
@property (nonatomic) UIOffset titlePositionAdjustment;
@end

@protocol UITabBarDelegate <NSObject>
@optional
- (void)tabBar:(UITabBar *)tabBar didSelectItem:(UITabBarItem *)item;
@end

@interface UITabBar : UIView
@property (nonatomic, weak, nullable) id<UITabBarDelegate> delegate;
@property (nonatomic, copy, nullable) NSArray<UITabBarItem *> *items;
@property (nonatomic, weak, nullable) UITabBarItem *selectedItem;
- (void)setItems:(nullable NSArray<UITabBarItem *> *)items animated:(BOOL)animated;
@property (nonatomic, strong, nullable) UIColor *barTintColor;
@property (nonatomic, strong, nullable) UIColor *unselectedItemTintColor;
@property (nonatomic, getter=isTranslucent) BOOL translucent;
@property (nonatomic) UITabBarItemPositioning itemPositioning;
@property (nonatomic, strong, nullable) UIImage *backgroundImage;
@property (nonatomic, strong, nullable) UIImage *shadowImage;
@end

@protocol UITabBarControllerDelegate <NSObject>
@optional
- (BOOL)tabBarController:(UITabBarController *)tabBarController shouldSelectViewController:(UIViewController *)viewController;
- (void)tabBarController:(UITabBarController *)tabBarController didSelectViewController:(UIViewController *)viewController;
@end

@interface UITabBarController : UIViewController <UITabBarDelegate>
@property (nonatomic, copy, nullable) NSArray<__kindof UIViewController *> *viewControllers;
- (void)setViewControllers:(nullable NSArray<__kindof UIViewController *> *)viewControllers animated:(BOOL)animated;
@property (nonatomic, assign, nullable) __kindof UIViewController *selectedViewController;
@property (nonatomic) NSUInteger selectedIndex;
@property (nonatomic, readonly) UITabBar *tabBar;
@property (nonatomic, weak, nullable) id<UITabBarControllerDelegate> delegate;
@property (nonatomic, readonly, nullable) UINavigationController *moreNavigationController;
@property (nonatomic, copy, nullable) NSArray<__kindof UIViewController *> *customizableViewControllers;
@end

@interface UIViewController (UITabBarControllerItem)
@property (nonatomic, strong, null_resettable) UITabBarItem *tabBarItem;
@property (nonatomic, readonly, nullable) UITabBarController *tabBarController;
@end

NS_ASSUME_NONNULL_END
