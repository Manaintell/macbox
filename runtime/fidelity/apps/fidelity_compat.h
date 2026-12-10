/* fidelity_compat.h - lets the gallery apps compile unchanged against both the real macOS SDK
 * and macbox's clean-room SDK (runtime/sdk), which declares only part of AppKit.
 * SPDX-License-Identifier: MIT OR Apache-2.0
 *
 * With the macOS SDK every class below has its own header and this file adds nothing.
 * With the macbox SDK the declarations below describe API that Darling's AppKit (Cocotron,
 * pinned c8d38d16) implements; they are written from the public AppKit documentation.
 */
#ifndef FIDELITY_COMPAT_H
#define FIDELITY_COMPAT_H
#import <AppKit/AppKit.h>

#if !__has_include(<AppKit/NSSlider.h>)
typedef NS_ENUM(NSUInteger, NSTickMarkPosition) { NSTickMarkPositionBelow = 0, NSTickMarkPositionAbove = 1 };
@interface NSSlider : NSControl
@property double minValue;
@property double maxValue;
@property NSInteger numberOfTickMarks;
@property NSTickMarkPosition tickMarkPosition;
@end
#endif

#if !__has_include(<AppKit/NSPopUpButton.h>)
@interface NSPopUpButton : NSButton
- (instancetype)initWithFrame:(NSRect)frame pullsDown:(BOOL)pullsDown;
- (void)addItemsWithTitles:(NSArray *)titles;
- (void)selectItemAtIndex:(NSInteger)index;
@end
#endif

#if !__has_include(<AppKit/NSProgressIndicator.h>)
@interface NSProgressIndicator : NSView
@property (getter=isIndeterminate) BOOL indeterminate;
@property double doubleValue;
@property double minValue;
@property double maxValue;
@end
#endif

#if !__has_include(<AppKit/NSBox.h>)
@interface NSBox : NSView
@property (copy) NSString *title;
@end
#endif

/* The window's default button (Return). Declared on NSWindow in the macOS SDK. */
#if !__has_include(<AppKit/NSButtonCell.h>)
@interface NSWindow (FidelityCompat)
- (BOOL)makeFirstResponder:(NSResponder *)responder;
@end
#endif

#if !__has_include(<AppKit/NSTabView.h>)
@interface NSTabViewItem : NSObject
- (instancetype)initWithIdentifier:(id)identifier;
@property (copy) NSString *label;
@property (strong) NSView *view;
@end
@interface NSTabView : NSView
- (void)addTabViewItem:(NSTabViewItem *)item;
- (void)selectTabViewItemAtIndex:(NSInteger)index;
@end
#endif

/* Set a property only where AppKit has it (scroller style, table style: macOS 10.7+/11+). */
#import <objc/message.h>
static inline void fidelity_setInteger(id obj, const char *setter, long value) {
    SEL s = sel_registerName(setter);
    if ([obj respondsToSelector:s]) ((void (*)(id, SEL, long))objc_msgSend)(obj, s, value);
}

/* Used by harness/fidelity_capture.m. */
#if !__has_include(<AppKit/NSColorSpace.h>)
@interface NSView (FidelityCompat)
- (NSRect)convertRect:(NSRect)rect toView:(NSView *)view;
- (NSView *)superview;
- (NSArray *)subviews;
@end
@interface NSColor (FidelityCompat)
- (NSColor *)colorUsingColorSpaceName:(NSString *)name;
- (CGFloat)redComponent;
- (CGFloat)greenComponent;
- (CGFloat)blueComponent;
@end
#define NSCalibratedRGBColorSpace @"NSCalibratedRGBColorSpace"
#endif

#endif
