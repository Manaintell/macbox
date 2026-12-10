// Runtime half of the version-skew shim (see compat_darling_20260608.h).
#import "compat_darling_20260608.h"
#import <AppKit/NSApplication.h>
#import <AppKit/NSWindow.h>
#import <Foundation/NSNotification.h>
#include <stdlib.h>

// The June AppKit has no -[NSScreen backingScaleFactor] (strings on the installed binary).
@implementation NSScreen (MacboxCompat20260608)
- (CGFloat)backingScaleFactor { return 1.0; }
@end

// -[NSView alphaValue]/-setAlphaValue: are NSUnimplementedMethod stubs in the June Cocotron
// (alphaValue returns 0), so every UIView reported alpha 0. Store the value (default 1.0) as
// Darling HEAD's AppKit does. Drawing does not apply it (neither does the June compositor).
#import <AppKit/NSView.h>
#import <objc/runtime.h>
static char kMacboxAlphaKey;
@implementation NSView (MacboxCompat20260608Alpha)
- (CGFloat)alphaValue
{
	NSNumber *n = objc_getAssociatedObject(self, &kMacboxAlphaKey);
	return n ? [n doubleValue] : 1.0;
}
- (void)setAlphaValue:(CGFloat)alpha
{
	objc_setAssociatedObject(self, &kMacboxAlphaKey, @(alpha), OBJC_ASSOCIATION_RETAIN_NONATOMIC);
}
@end

bool CGAffineTransformEqualToTransform(CGAffineTransform t1, CGAffineTransform t2)
{
	return t1.a == t2.a && t1.b == t2.b && t1.c == t2.c && t1.d == t2.d && t1.tx == t2.tx && t1.ty == t2.ty;
}

// Launch activation. On macOS (and in Darling HEAD's AppKit, -[NSApplication _becomeActive]) an
// application that finishes launching in the foreground becomes active even before, or without, a
// key window. The June Cocotron only reports activation from an X11 FocusIn on one of its windows
// and its -activateIgnoringOtherApps: is NSUnimplementedMethod, so a UIKit app that shows no window
// (or runs without a window manager that focuses it) stays UIApplicationStateInactive forever.
// After launch, if no window took the focus within 0.3 s, post the two activation notifications
// once. Set MACBOX_UIKIT_NO_LAUNCH_ACTIVATION=1 to disable.
@interface MacboxLaunchActivation : NSObject
@end
@implementation MacboxLaunchActivation
+ (void)load
{
	if (getenv("MACBOX_UIKIT_NO_LAUNCH_ACTIVATION")) return;
	[[NSNotificationCenter defaultCenter] addObserver:self selector:@selector(launched:)
	                                             name:NSApplicationDidFinishLaunchingNotification object:nil];
}
+ (void)launched:(NSNotification *)n
{
	[self performSelector:@selector(activateIfNeeded) withObject:nil afterDelay:0.3];
}
+ (void)activateIfNeeded
{
	if ([NSApp isActive] || [NSApp keyWindow] != nil) return;
	NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
	[nc postNotificationName:NSApplicationWillBecomeActiveNotification object:NSApp];
	[nc postNotificationName:NSApplicationDidBecomeActiveNotification object:NSApp];
}
@end
