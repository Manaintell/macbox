/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * NSStackView. Darling's class is a forwarding stub (an NSView subclass with no
 * behaviour); the macbox compat library implements the API below by arranging
 * the views directly (no constraint objects are created).
 * Enum values and defaults (horizontal, spacing 8, gravity-areas distribution,
 * centre alignment) cross-checked against darling-cocotron
 * AppKit/include/AppKit/NSStackView.h and AppKit/NSStackView.m. */
#ifndef _MACBOX_NSSTACKVIEW_H
#define _MACBOX_NSSTACKVIEW_H
#include <AppKit/NSView.h>
typedef NS_ENUM(NSInteger, NSUserInterfaceLayoutOrientation) {
    NSUserInterfaceLayoutOrientationHorizontal = 0, NSUserInterfaceLayoutOrientationVertical = 1
};
typedef NS_ENUM(NSInteger, NSStackViewGravity) {
    NSStackViewGravityTop = 1, NSStackViewGravityLeading = 1, NSStackViewGravityCenter = 2,
    NSStackViewGravityBottom = 3, NSStackViewGravityTrailing = 3
};
typedef NS_ENUM(NSInteger, NSStackViewDistribution) {
    NSStackViewDistributionGravityAreas = -1, NSStackViewDistributionFill = 0,
    NSStackViewDistributionFillEqually = 1, NSStackViewDistributionFillProportionally = 2,
    NSStackViewDistributionEqualSpacing = 3, NSStackViewDistributionEqualCentering = 4
};

@interface NSStackView : NSView
+ (instancetype)stackViewWithViews:(NSArray<NSView *> *)views;
@property NSUserInterfaceLayoutOrientation orientation;
@property NSLayoutAttribute alignment;
@property NSStackViewDistribution distribution;
@property CGFloat spacing;
@property NSEdgeInsets edgeInsets;
@property BOOL detachesHiddenViews;
@property (readonly, copy) NSArray<__kindof NSView *> *arrangedSubviews;
@property (readonly, copy) NSArray<__kindof NSView *> *views;
- (void)addArrangedSubview:(NSView *)view;
- (void)insertArrangedSubview:(NSView *)view atIndex:(NSInteger)index;
- (void)removeArrangedSubview:(NSView *)view;
- (void)addView:(NSView *)view inGravity:(NSStackViewGravity)gravity;
- (void)removeView:(NSView *)view;
- (void)setCustomSpacing:(CGFloat)spacing afterView:(NSView *)view;
- (CGFloat)customSpacingAfterView:(NSView *)view;
- (void)setHuggingPriority:(NSLayoutPriority)priority forOrientation:(NSLayoutConstraintOrientation)orientation;
- (NSLayoutPriority)huggingPriorityForOrientation:(NSLayoutConstraintOrientation)orientation;
@end
#endif
