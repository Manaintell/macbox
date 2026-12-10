/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0 */
#ifndef _MACBOX_NSVIEW_H
#define _MACBOX_NSVIEW_H
#include <AppKit/NSResponder.h>
@class NSWindow, NSColor;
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
- (void)removeFromSuperview;
- (BOOL)isDescendantOf:(NSView *)view;
@property NSRect frame;
@property NSRect bounds;
- (void)setFrameOrigin:(NSPoint)newOrigin;
- (void)setFrameSize:(NSSize)newSize;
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
- (void)setNeedsDisplayInRect:(NSRect)invalidRect;
- (NSPoint)convertPoint:(NSPoint)point fromView:(NSView *)view;
- (NSPoint)convertPoint:(NSPoint)point toView:(NSView *)view;
- (NSView *)hitTest:(NSPoint)point;
- (void)viewDidMoveToWindow;
- (BOOL)lockFocusIfCanDraw;
- (void)lockFocus;
- (void)unlockFocus;
@end
#endif
