// macbox runtime/uikit extension: a minimal UIScrollView (absent from Darling UIKit at 0f49f030).
// Content scrolls by moving the view's bounds origin (contentOffset == bounds.origin, as in UIKit).
// Implemented: contentSize, contentOffset (+animated: without animation), contentInset (stored),
// scrollEnabled, pagingEnabled, bounces (stored; no rubber-banding), directional dragging from
// touches, mouse-wheel scrolling, delegate callbacks listed below, and canCancelContentTouches:
// a drag of more than 10 pt that starts on a control inside the scroll view cancels the control's
// touch and scrolls instead. Not implemented: deceleration/momentum, zooming, scroll indicators,
// content insets in clamping, adjustedContentInset, refresh control.
#pragma once
#import <UIKit/UIView.h>
#import <UIKit/UIGeometry.h>
#import <UIKit/UIEvent.h>
@class UIScrollView;

@protocol UIScrollViewDelegate <NSObject>
@optional
- (void)scrollViewDidScroll:(UIScrollView *)scrollView;
- (void)scrollViewWillBeginDragging:(UIScrollView *)scrollView;
- (void)scrollViewDidEndDragging:(UIScrollView *)scrollView willDecelerate:(BOOL)decelerate;
- (void)scrollViewDidEndDecelerating:(UIScrollView *)scrollView;
- (void)scrollViewDidEndScrollingAnimation:(UIScrollView *)scrollView;
@end

@interface UIScrollView : UIView
@property (nonatomic) CGPoint contentOffset;
@property (nonatomic) CGSize contentSize;
@property (nonatomic) UIEdgeInsets contentInset;
@property (nonatomic, weak) id<UIScrollViewDelegate> delegate;
@property (nonatomic, getter=isScrollEnabled) BOOL scrollEnabled;
@property (nonatomic, getter=isPagingEnabled) BOOL pagingEnabled;
@property (nonatomic) BOOL bounces;
@property (nonatomic) BOOL alwaysBounceVertical;
@property (nonatomic) BOOL alwaysBounceHorizontal;
@property (nonatomic) BOOL showsVerticalScrollIndicator;
@property (nonatomic) BOOL showsHorizontalScrollIndicator;
@property (nonatomic) BOOL canCancelContentTouches;
@property (nonatomic) BOOL delaysContentTouches;
@property (nonatomic, readonly, getter=isTracking) BOOL tracking;
@property (nonatomic, readonly, getter=isDragging) BOOL dragging;
@property (nonatomic, readonly, getter=isDecelerating) BOOL decelerating;
- (void)setContentOffset:(CGPoint)contentOffset animated:(BOOL)animated;
- (void)scrollRectToVisible:(CGRect)rect animated:(BOOL)animated;
@end
