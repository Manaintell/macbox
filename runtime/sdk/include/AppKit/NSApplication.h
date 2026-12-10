/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0 */
#ifndef _MACBOX_NSAPPLICATION_H
#define _MACBOX_NSAPPLICATION_H
#include <AppKit/NSResponder.h>
#include <AppKit/NSEvent.h>
@class NSApplication, NSWindow, NSMenu, NSImage;
typedef NS_ENUM(NSInteger, NSApplicationActivationPolicy) {
    NSApplicationActivationPolicyRegular = 0, NSApplicationActivationPolicyAccessory = 1,
    NSApplicationActivationPolicyProhibited = 2
};
typedef NS_ENUM(NSUInteger, NSApplicationTerminateReply) {
    NSTerminateCancel = 0, NSTerminateNow = 1, NSTerminateLater = 2
};
typedef NSString *NSRunLoopMode;

@protocol NSApplicationDelegate <NSObject>
@optional
- (void)applicationWillFinishLaunching:(NSNotification *)notification;
- (void)applicationDidFinishLaunching:(NSNotification *)notification;
- (NSApplicationTerminateReply)applicationShouldTerminate:(NSApplication *)sender;
- (void)applicationWillTerminate:(NSNotification *)notification;
- (BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication *)sender;
- (void)applicationDidBecomeActive:(NSNotification *)notification;
@end

@interface NSApplication : NSResponder
@property (class, readonly, strong) __kindof NSApplication *sharedApplication;
@property (weak) id<NSApplicationDelegate> delegate;
- (void)run;
- (void)stop:(id)sender;
- (void)terminate:(id)sender;
- (void)finishLaunching;
@property (readonly, getter=isRunning) BOOL running;
@property (readonly, getter=isActive) BOOL active;
- (BOOL)setActivationPolicy:(NSApplicationActivationPolicy)activationPolicy;
- (NSApplicationActivationPolicy)activationPolicy;
- (void)activateIgnoringOtherApps:(BOOL)flag; /* Darling: stub, only logs "unimplemented" */
@property (strong) NSMenu *mainMenu;
@property (strong) NSImage *applicationIconImage;
@property (readonly, copy) NSArray<NSWindow *> *windows;
@property (readonly, weak) NSWindow *keyWindow;
@property (readonly, weak) NSWindow *mainWindow;
@property (readonly, strong) NSEvent *currentEvent;
- (NSEvent *)nextEventMatchingMask:(NSEventMask)mask untilDate:(NSDate *)expiration inMode:(NSRunLoopMode)mode dequeue:(BOOL)deqFlag;
- (void)sendEvent:(NSEvent *)event;
- (void)postEvent:(NSEvent *)event atStart:(BOOL)flag;
- (void)updateWindows;
- (BOOL)sendAction:(SEL)action to:(id)target from:(id)sender;
- (void)orderFrontStandardAboutPanel:(id)sender;
- (void)hide:(id)sender;
- (void)unhide:(id)sender;
@end

__BEGIN_DECLS
APPKIT_EXTERN __kindof NSApplication *NSApp;
APPKIT_EXTERN int NSApplicationMain(int argc, const char *argv[]);
APPKIT_EXTERN NSNotificationName const NSApplicationDidFinishLaunchingNotification;
APPKIT_EXTERN NSNotificationName const NSApplicationWillTerminateNotification;
__END_DECLS
#endif
