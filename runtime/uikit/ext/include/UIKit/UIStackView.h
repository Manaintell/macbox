// macbox runtime/uikit extension: UIStackView (absent from Darling UIKit at 0f49f030), after
// Apple's public UIKit documentation. Like UIKit's, it arranges its arranged subviews by
// generating Auto Layout constraints (ext/MacboxUIKitLayout.m), so stacks nest and size to their
// content. Distributions: fill, fillEqually, fillProportionally (laid out as fill), equalSpacing,
// equalCentering (laid out as equalSpacing). Alignments: fill, leading/top, center,
// trailing/bottom (baselines are laid out as leading).
#pragma once
#import <UIKit/NSLayoutConstraint.h>

typedef NS_ENUM(NSInteger, UIStackViewDistribution) {
    UIStackViewDistributionFill = 0,
    UIStackViewDistributionFillEqually,
    UIStackViewDistributionFillProportionally,
    UIStackViewDistributionEqualSpacing,
    UIStackViewDistributionEqualCentering,
};

typedef NS_ENUM(NSInteger, UIStackViewAlignment) {
    UIStackViewAlignmentFill,
    UIStackViewAlignmentLeading,
    UIStackViewAlignmentTop = UIStackViewAlignmentLeading,
    UIStackViewAlignmentFirstBaseline,
    UIStackViewAlignmentCenter,
    UIStackViewAlignmentTrailing,
    UIStackViewAlignmentBottom = UIStackViewAlignmentTrailing,
    UIStackViewAlignmentLastBaseline,
};

static const CGFloat UIStackViewSpacingUseDefault = 3.40282347e+38F;
static const CGFloat UIStackViewSpacingUseSystem = 1.17549435e-38F;

NS_ASSUME_NONNULL_BEGIN
@interface UIStackView : UIView
- (instancetype)initWithFrame:(CGRect)frame;
- (instancetype)initWithArrangedSubviews:(NSArray<__kindof UIView *> *)views;
@property (nonatomic, readonly, copy) NSArray<__kindof UIView *> *arrangedSubviews;
- (void)addArrangedSubview:(UIView *)view;
- (void)removeArrangedSubview:(UIView *)view;
- (void)insertArrangedSubview:(UIView *)view atIndex:(NSUInteger)stackIndex;
@property (nonatomic) UILayoutConstraintAxis axis;
@property (nonatomic) UIStackViewDistribution distribution;
@property (nonatomic) UIStackViewAlignment alignment;
@property (nonatomic) CGFloat spacing;
- (void)setCustomSpacing:(CGFloat)spacing afterView:(UIView *)arrangedSubview;
- (CGFloat)customSpacingAfterView:(UIView *)arrangedSubview;
@property (nonatomic, getter=isBaselineRelativeArrangement) BOOL baselineRelativeArrangement;
@property (nonatomic, getter=isLayoutMarginsRelativeArrangement) BOOL layoutMarginsRelativeArrangement;
@end
NS_ASSUME_NONNULL_END
