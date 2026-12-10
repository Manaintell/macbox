/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * NSScrollView and NSClipView. NSBorderType values cross-checked against the
 * headers in darling-cocotron AppKit/include/AppKit. */
#ifndef _MACBOX_NSSCROLLVIEW_H
#define _MACBOX_NSSCROLLVIEW_H
#include <AppKit/NSView.h>
@class NSColor;
typedef NS_ENUM(NSUInteger, NSBorderType) {
    NSNoBorder = 0, NSLineBorder = 1, NSBezelBorder = 2, NSGrooveBorder = 3
};
@interface NSClipView : NSView
@property (strong) __kindof NSView *documentView;
@property (copy) NSColor *backgroundColor;
@property BOOL drawsBackground;
- (void)scrollToPoint:(NSPoint)newOrigin;
@end
@interface NSScrollView : NSView
- (instancetype)initWithFrame:(NSRect)frameRect;
@property (strong) __kindof NSView *documentView;
@property (strong) NSClipView *contentView;
@property (readonly) NSRect documentVisibleRect;
@property (readonly) NSSize contentSize;
@property BOOL hasVerticalScroller;
@property BOOL hasHorizontalScroller;
@property BOOL autohidesScrollers;
@property NSBorderType borderType;
@property (copy) NSColor *backgroundColor;
@property BOOL drawsBackground;
- (void)reflectScrolledClipView:(NSClipView *)cView;
@end
#endif
