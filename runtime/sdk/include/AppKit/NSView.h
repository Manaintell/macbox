/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0 */
#ifndef _MACBOX_NSVIEW_H
#define _MACBOX_NSVIEW_H
#include <AppKit/NSResponder.h>
#include <AppKit/NSLayoutConstraint.h>
@class NSWindow, NSColor, NSScrollView, NSBitmapImageRep, NSImage;
typedef NS_ENUM(NSInteger, NSFocusRingType) { NSFocusRingTypeDefault = 0, NSFocusRingTypeNone = 1, NSFocusRingTypeExterior = 2 };
typedef NS_ENUM(NSInteger, NSWindowOrderingMode) { NSWindowAbove = 1, NSWindowBelow = -1, NSWindowOut = 0 };
typedef NS_ENUM(NSInteger, NSUserInterfaceLayoutDirection) {
    NSUserInterfaceLayoutDirectionLeftToRight = 0, NSUserInterfaceLayoutDirectionRightToLeft = 1
};
__BEGIN_DECLS
APPKIT_EXTERN NSNotificationName const NSViewFrameDidChangeNotification;
__END_DECLS
typedef NS_OPTIONS(NSUInteger, NSAutoresizingMaskOptions) {
    NSViewNotSizable = 0, NSViewMinXMargin = 1, NSViewWidthSizable = 2, NSViewMaxXMargin = 4,
    NSViewMinYMargin = 8, NSViewHeightSizable = 16, NSViewMaxYMargin = 32
};
@interface NSView : NSResponder
- (instancetype)initWithFrame:(NSRect)frameRect;
@property (readonly, assign) NSWindow *window;
@property (readonly, assign) NSView *superview;
@property (copy) NSArray<__kindof NSView *> *subviews;
- (void)addSubview:(NSView *)view;
- (void)addSubview:(NSView *)view positioned:(NSWindowOrderingMode)place relativeTo:(NSView *)otherView;
- (void)replaceSubview:(NSView *)oldView with:(NSView *)newView;
- (__kindof NSView *)viewWithTag:(NSInteger)tag;
- (NSView *)ancestorSharedWithView:(NSView *)view; /* macbox compat (Darling's only logs) */
@property (readonly, strong) NSScrollView *enclosingScrollView;
- (void)removeFromSuperview;
- (BOOL)isDescendantOf:(NSView *)view;
@property NSRect frame;
@property NSRect bounds;
- (void)setFrameOrigin:(NSPoint)newOrigin;
- (void)setFrameSize:(NSSize)newSize;
- (void)setBoundsOrigin:(NSPoint)newOrigin;
- (void)setBoundsSize:(NSSize)newSize;
@property (readonly) NSRect visibleRect;
@property (readonly, getter=isHiddenOrHasHiddenAncestor) BOOL hiddenOrHasHiddenAncestor;
@property (readonly, getter=isOpaque) BOOL opaque;
@property BOOL postsFrameChangedNotifications;
@property NSFocusRingType focusRingType;
@property (copy) NSString *identifier;
- (void)resizeSubviewsWithOldSize:(NSSize)oldSize;
- (void)resizeWithOldSuperviewSize:(NSSize)oldSize;
@property (getter=isHidden) BOOL hidden;
@property (readonly, getter=isFlipped) BOOL flipped;
@property BOOL needsDisplay;
@property BOOL wantsLayer;
@property NSAutoresizingMaskOptions autoresizingMask;
@property BOOL autoresizesSubviews;
@property NSInteger tag;
@property (copy) NSString *toolTip;
- (void)drawRect:(NSRect)dirtyRect;
- (void)display;
- (void)displayIfNeeded;
- (NSRect)centerScanRect:(NSRect)rect;
- (void)scrollPoint:(NSPoint)point;
- (BOOL)scrollRectToVisible:(NSRect)rect;
- (void)setNeedsDisplayInRect:(NSRect)invalidRect;
- (NSPoint)convertPoint:(NSPoint)point fromView:(NSView *)view;
- (NSPoint)convertPoint:(NSPoint)point toView:(NSView *)view;
- (NSRect)convertRect:(NSRect)rect fromView:(NSView *)view;
- (NSRect)convertRect:(NSRect)rect toView:(NSView *)view;
- (NSView *)hitTest:(NSPoint)point;
- (void)viewWillMoveToWindow:(NSWindow *)newWindow;
- (void)viewDidMoveToWindow;
- (void)viewDidMoveToSuperview;
- (BOOL)acceptsFirstMouse:(NSEvent *)event;               /* macbox compat (Darling's only logs) */
@property (readonly) BOOL mouseDownCanMoveWindow;         /* macbox compat (Darling's only logs) */
@property (readonly) BOOL canBecomeKeyView;
@property (assign) NSView *nextKeyView;
- (BOOL)lockFocusIfCanDraw;
- (void)lockFocus;
- (void)unlockFocus;
@end

/* Auto Layout. Darling's AppKit has only the translatesAutoresizingMask and
 * hugging/compression-priority accessors; everything else in this category is
 * implemented by the macbox compat library (runtime/sdk/compat/MacboxCompatLayout.m),
 * a small direct solver for common constraint patterns. */
@interface NSView (NSConstraintBasedLayout)
@property BOOL translatesAutoresizingMaskIntoConstraints;
- (NSLayoutPriority)contentHuggingPriorityForOrientation:(NSLayoutConstraintOrientation)orientation;
- (void)setContentHuggingPriority:(NSLayoutPriority)priority forOrientation:(NSLayoutConstraintOrientation)orientation;
- (NSLayoutPriority)contentCompressionResistancePriorityForOrientation:(NSLayoutConstraintOrientation)orientation;
- (void)setContentCompressionResistancePriority:(NSLayoutPriority)priority forOrientation:(NSLayoutConstraintOrientation)orientation;
@property (readonly, strong) NSLayoutXAxisAnchor *leadingAnchor;
@property (readonly, strong) NSLayoutXAxisAnchor *trailingAnchor;
@property (readonly, strong) NSLayoutXAxisAnchor *leftAnchor;
@property (readonly, strong) NSLayoutXAxisAnchor *rightAnchor;
@property (readonly, strong) NSLayoutYAxisAnchor *topAnchor;
@property (readonly, strong) NSLayoutYAxisAnchor *bottomAnchor;
@property (readonly, strong) NSLayoutDimension *widthAnchor;
@property (readonly, strong) NSLayoutDimension *heightAnchor;
@property (readonly, strong) NSLayoutXAxisAnchor *centerXAnchor;
@property (readonly, strong) NSLayoutYAxisAnchor *centerYAnchor;
@property (readonly, copy) NSArray<__kindof NSLayoutConstraint *> *constraints;
- (void)addConstraint:(NSLayoutConstraint *)constraint;
- (void)addConstraints:(NSArray<__kindof NSLayoutConstraint *> *)constraints;
- (void)removeConstraint:(NSLayoutConstraint *)constraint;
- (void)removeConstraints:(NSArray<__kindof NSLayoutConstraint *> *)constraints;
@property (readonly) NSSize intrinsicContentSize;
- (void)invalidateIntrinsicContentSize;
@property (readonly) NSSize fittingSize;
@property BOOL needsLayout;
- (void)layout;
- (void)layoutSubtreeIfNeeded;
@property BOOL needsUpdateConstraints;
- (void)updateConstraints;
- (void)updateConstraintsForSubtreeIfNeeded;
@end
__BEGIN_DECLS
APPKIT_EXTERN const CGFloat NSViewNoIntrinsicMetric;
__END_DECLS
#endif
