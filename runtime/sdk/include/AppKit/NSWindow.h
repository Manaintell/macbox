/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0 */
#ifndef _MACBOX_NSWINDOW_H
#define _MACBOX_NSWINDOW_H
#include <AppKit/NSResponder.h>
#include <AppKit/NSEvent.h>
@class NSView, NSColor, NSScreen, NSWindowController, NSViewController;
typedef NS_OPTIONS(NSUInteger, NSWindowStyleMask) {
    NSWindowStyleMaskBorderless = 0, NSWindowStyleMaskTitled = 1 << 0,
    NSWindowStyleMaskClosable = 1 << 1, NSWindowStyleMaskMiniaturizable = 1 << 2,
    NSWindowStyleMaskResizable = 1 << 3, NSWindowStyleMaskUnifiedTitleAndToolbar = 1 << 12,
    NSWindowStyleMaskFullScreen = 1 << 14, NSWindowStyleMaskFullSizeContentView = 1 << 15
};
#define NSBorderlessWindowMask NSWindowStyleMaskBorderless
#define NSTitledWindowMask NSWindowStyleMaskTitled
#define NSClosableWindowMask NSWindowStyleMaskClosable
#define NSMiniaturizableWindowMask NSWindowStyleMaskMiniaturizable
#define NSResizableWindowMask NSWindowStyleMaskResizable
typedef NS_ENUM(NSUInteger, NSBackingStoreType) {
    NSBackingStoreRetained = 0, NSBackingStoreNonretained = 1, NSBackingStoreBuffered = 2
};
typedef NSInteger NSWindowLevel;
static const NSWindowLevel NSNormalWindowLevel = 0;
static const NSWindowLevel NSFloatingWindowLevel = 3;
typedef NSString *NSNotificationName;

@protocol NSWindowDelegate <NSObject>
@optional
- (BOOL)windowShouldClose:(NSWindow *)sender;
- (void)windowWillClose:(NSNotification *)notification;
- (void)windowDidBecomeKey:(NSNotification *)notification;
- (void)windowDidResize:(NSNotification *)notification;
- (void)windowDidMove:(NSNotification *)notification;
@end

@interface NSWindow : NSResponder
- (instancetype)initWithContentRect:(NSRect)contentRect styleMask:(NSWindowStyleMask)style backing:(NSBackingStoreType)backingStoreType defer:(BOOL)flag;
- (instancetype)initWithContentRect:(NSRect)contentRect styleMask:(NSWindowStyleMask)style backing:(NSBackingStoreType)backingStoreType defer:(BOOL)flag screen:(NSScreen *)screen;
@property (copy) NSString *title;
@property (strong) __kindof NSView *contentView;
@property (weak) id<NSWindowDelegate> delegate;
@property (readonly) NSInteger windowNumber;
@property NSWindowStyleMask styleMask;
@property (readonly) NSRect frame;
- (void)setFrame:(NSRect)frameRect display:(BOOL)flag;
- (void)setFrameOrigin:(NSPoint)point;
- (void)setContentSize:(NSSize)size;
- (NSRect)contentRectForFrameRect:(NSRect)frameRect;
- (NSRect)frameRectForContentRect:(NSRect)contentRect;
- (void)center;
- (void)setFrame:(NSRect)frameRect display:(BOOL)displayFlag animate:(BOOL)animateFlag;
- (void)setFrameTopLeftPoint:(NSPoint)point;
- (NSPoint)cascadeTopLeftFromPoint:(NSPoint)topLeftPoint;
- (BOOL)setFrameAutosaveName:(NSString *)name;
@property NSSize minSize;
@property NSSize maxSize;
@property BOOL hasShadow;
@property BOOL ignoresMouseEvents;
@property (strong) NSView *initialFirstResponder;
@property (readonly, getter=isZoomed) BOOL zoomed;
- (void)zoom:(id)sender;
@property (readonly, strong) __kindof NSWindowController *windowController;
/* macbox compat: Darling's NSWindow has no content view controller. The setter
 * installs viewController.view as the content view and keeps a strong reference. */
@property (strong) NSViewController *contentViewController;
+ (instancetype)windowWithContentViewController:(NSViewController *)contentViewController;
/* macbox compat: runs the compat Auto Layout pass on the content view now. */
- (void)layoutIfNeeded;
- (void)makeKeyAndOrderFront:(id)sender;
- (void)orderFront:(id)sender;
- (void)orderFrontRegardless;
- (void)orderOut:(id)sender;
- (void)makeKeyWindow;
- (void)makeMainWindow;
- (void)close;
- (void)performClose:(id)sender;
- (void)miniaturize:(id)sender;
- (void)display;
- (void)update;
- (BOOL)makeFirstResponder:(NSResponder *)responder;
@property (readonly, weak) NSResponder *firstResponder;
@property (readonly, getter=isVisible) BOOL visible;
@property (readonly, getter=isKeyWindow) BOOL keyWindow;
@property (readonly, getter=isMainWindow) BOOL mainWindow;
@property (copy) NSColor *backgroundColor;
@property (getter=isReleasedWhenClosed) BOOL releasedWhenClosed;
@property NSWindowLevel level;
@property (getter=isOpaque) BOOL opaque;
@property CGFloat alphaValue;
@property BOOL acceptsMouseMovedEvents;
@property (readonly, strong) NSScreen *screen;
- (void)sendEvent:(NSEvent *)event;
- (NSEvent *)nextEventMatchingMask:(NSEventMask)mask;
- (NSPoint)mouseLocationOutsideOfEventStream;
@end

__BEGIN_DECLS
APPKIT_EXTERN NSNotificationName const NSWindowWillCloseNotification;
APPKIT_EXTERN NSNotificationName const NSWindowDidBecomeKeyNotification;
APPKIT_EXTERN NSNotificationName const NSWindowDidResizeNotification;
__END_DECLS
#endif
