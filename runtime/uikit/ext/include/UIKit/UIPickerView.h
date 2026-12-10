// macbox runtime/uikit extension: UIRefreshControl, UISearchBar, UISearchController,
// UIPickerView and UIDatePicker (absent from Darling UIKit at 0f49f030), after Apple's public UIKit
// documentation. Implemented in ext/MacboxUIKitPickers.m; drawn flat in the iOS light appearance.
//   - UIRefreshControl: set as a scroll view's (or UITableViewController's) refreshControl;
//     pulling 60 points past the top and releasing sends UIControlEventValueChanged and keeps a
//     60-point band with a spinner until -endRefreshing.
//   - UISearchBar: a rounded search field (a UISearchTextField, i.e. UITextField) with an
//     optional Cancel button; the delegate gets textDidChange, searchButtonClicked (Return) and
//     cancelButtonClicked. UISearchController owns one and calls its searchResultsUpdater; as a
//     navigationItem.searchController its bar is shown under the navigation bar.
//   - UIPickerView: wheel-style columns (32-point rows, the selected row in a grey band); drag a
//     column, use the mouse wheel over it, or tap a row above or below the band to select.
//   - UIDatePicker: wheels for the date, time, date-and-time and count-down modes (every
//     preferredDatePickerStyle is drawn as wheels), in the Gregorian calendar of the local time
//     zone, with minimumDate/maximumDate and minuteInterval.
#pragma once
#import <UIKit/MacboxUIKitAdditions.h>
#import <UIKit/UIControl.h>
#import <UIKit/UITextField.h>
#import <UIKit/UIScrollView.h>
#import <UIKit/UINavigationController.h>

NS_ASSUME_NONNULL_BEGIN

@interface UIRefreshControl : UIControl
- (instancetype)init;
@property (nonatomic, readonly, getter=isRefreshing) BOOL refreshing;
@property (nonatomic, strong, nullable) NSAttributedString *attributedTitle;
- (void)beginRefreshing;
- (void)endRefreshing;
@end

// --- search -----------------------------------------------------------------------------------
typedef NS_ENUM(NSUInteger, UISearchBarStyle) { UISearchBarStyleDefault, UISearchBarStyleProminent, UISearchBarStyleMinimal };

@interface UISearchTextField : UITextField
@end

@class UISearchBar;
@protocol UISearchBarDelegate <NSObject>
@optional
- (BOOL)searchBarShouldBeginEditing:(UISearchBar *)searchBar;
- (void)searchBarTextDidBeginEditing:(UISearchBar *)searchBar;
- (BOOL)searchBarShouldEndEditing:(UISearchBar *)searchBar;
- (void)searchBarTextDidEndEditing:(UISearchBar *)searchBar;
- (void)searchBar:(UISearchBar *)searchBar textDidChange:(NSString *)searchText;
- (BOOL)searchBar:(UISearchBar *)searchBar shouldChangeTextInRange:(NSRange)range replacementText:(NSString *)text;
- (void)searchBarSearchButtonClicked:(UISearchBar *)searchBar;
- (void)searchBarCancelButtonClicked:(UISearchBar *)searchBar;
@end

@interface UISearchBar : UIView
- (instancetype)initWithFrame:(CGRect)frame;
@property (nonatomic, weak, nullable) id<UISearchBarDelegate> delegate;
@property (nonatomic, copy, nullable) NSString *text;
@property (nonatomic, copy, nullable) NSString *placeholder;
@property (nonatomic, copy, nullable) NSString *prompt;
@property (nonatomic) BOOL showsCancelButton;
- (void)setShowsCancelButton:(BOOL)showsCancelButton animated:(BOOL)animated;
@property (nonatomic) UISearchBarStyle searchBarStyle;
@property (nonatomic, strong, nullable) UIColor *barTintColor;
@property (nonatomic, readonly) UISearchTextField *searchTextField;
@property (nonatomic, copy, nullable) NSArray<NSString *> *scopeButtonTitles;   // stored
@property (nonatomic) NSInteger selectedScopeButtonIndex;                       // stored
@property (nonatomic) BOOL showsScopeBar;                                       // stored
@property (nonatomic) UITextAutocapitalizationType autocapitalizationType;
@property (nonatomic) UITextAutocorrectionType autocorrectionType;
@property (nonatomic) UIKeyboardType keyboardType;
@end

@class UISearchController;
@protocol UISearchResultsUpdating <NSObject>
@required
- (void)updateSearchResultsForSearchController:(UISearchController *)searchController;
@end
@protocol UISearchControllerDelegate <NSObject>
@optional
- (void)willPresentSearchController:(UISearchController *)searchController;
- (void)didPresentSearchController:(UISearchController *)searchController;
- (void)willDismissSearchController:(UISearchController *)searchController;
- (void)didDismissSearchController:(UISearchController *)searchController;
@end

@interface UISearchController : UIViewController
- (instancetype)initWithSearchResultsController:(nullable UIViewController *)searchResultsController;
@property (nonatomic, readonly) UISearchBar *searchBar;
@property (nonatomic, weak, nullable) id<UISearchResultsUpdating> searchResultsUpdater;
@property (nonatomic, weak, nullable) id<UISearchControllerDelegate> delegate;
@property (nonatomic, strong, readonly, nullable) UIViewController *searchResultsController;
@property (nonatomic, getter=isActive) BOOL active;
@property (nonatomic) BOOL obscuresBackgroundDuringPresentation;
@property (nonatomic) BOOL dimsBackgroundDuringPresentation;
@property (nonatomic) BOOL hidesNavigationBarDuringPresentation;
@property (nonatomic) BOOL automaticallyShowsCancelButton;
@end

// --- pickers ----------------------------------------------------------------------------------
@class UIPickerView;
@protocol UIPickerViewDataSource <NSObject>
@required
- (NSInteger)numberOfComponentsInPickerView:(UIPickerView *)pickerView;
- (NSInteger)pickerView:(UIPickerView *)pickerView numberOfRowsInComponent:(NSInteger)component;
@end
@protocol UIPickerViewDelegate <NSObject>
@optional
- (CGFloat)pickerView:(UIPickerView *)pickerView widthForComponent:(NSInteger)component;
- (CGFloat)pickerView:(UIPickerView *)pickerView rowHeightForComponent:(NSInteger)component;
- (nullable NSString *)pickerView:(UIPickerView *)pickerView titleForRow:(NSInteger)row forComponent:(NSInteger)component;
- (nullable NSAttributedString *)pickerView:(UIPickerView *)pickerView attributedTitleForRow:(NSInteger)row forComponent:(NSInteger)component;
- (void)pickerView:(UIPickerView *)pickerView didSelectRow:(NSInteger)row inComponent:(NSInteger)component;
@end

@interface UIPickerView : UIView
@property (nonatomic, weak, nullable) id<UIPickerViewDataSource> dataSource;
@property (nonatomic, weak, nullable) id<UIPickerViewDelegate> delegate;
@property (nonatomic, readonly) NSInteger numberOfComponents;
- (NSInteger)numberOfRowsInComponent:(NSInteger)component;
- (CGSize)rowSizeForComponent:(NSInteger)component;
- (void)reloadAllComponents;
- (void)reloadComponent:(NSInteger)component;
- (void)selectRow:(NSInteger)row inComponent:(NSInteger)component animated:(BOOL)animated;
- (NSInteger)selectedRowInComponent:(NSInteger)component;
@property (nonatomic) BOOL showsSelectionIndicator;
@end

typedef NS_ENUM(NSInteger, UIDatePickerMode) {
    UIDatePickerModeTime,
    UIDatePickerModeDate,
    UIDatePickerModeDateAndTime,
    UIDatePickerModeCountDownTimer,
    UIDatePickerModeYearAndMonth,
};
typedef NS_ENUM(NSInteger, UIDatePickerStyle) {
    UIDatePickerStyleAutomatic,
    UIDatePickerStyleWheels,
    UIDatePickerStyleCompact,
    UIDatePickerStyleInline,
};

@interface UIDatePicker : UIControl
@property (nonatomic) UIDatePickerMode datePickerMode;
@property (nonatomic) UIDatePickerStyle preferredDatePickerStyle;
@property (nonatomic, readonly) UIDatePickerStyle datePickerStyle;
@property (nonatomic, strong) NSDate *date;
- (void)setDate:(NSDate *)date animated:(BOOL)animated;
@property (nonatomic, strong, nullable) NSDate *minimumDate;
@property (nonatomic, strong, nullable) NSDate *maximumDate;
@property (nonatomic) NSInteger minuteInterval;
@property (nonatomic) NSTimeInterval countDownDuration;
@property (nonatomic, strong, nullable) NSLocale *locale;
@property (nonatomic, copy, null_resettable) NSCalendar *calendar;
@property (nonatomic, strong, nullable) NSTimeZone *timeZone;
@end

NS_ASSUME_NONNULL_END
