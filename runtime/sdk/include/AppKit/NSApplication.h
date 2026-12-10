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
/* darling-cocotron AppKit/include/AppKit/NSApplication.h */
typedef NSInteger NSModalResponse;
static const NSModalResponse NSModalResponseOK = 1;
static const NSModalResponse NSModalResponseCancel = 0;
static const NSModalResponse NSModalResponseStop = -1000;
static const NSModalResponse NSModalResponseAbort = -1001;
static const NSModalResponse NSModalResponseContinue = -1002;
typedef struct _NSModalSession *NSModalSession;
/* Darling's values (darling-cocotron NSApplication.h); macOS uses 10 for NSInformationalRequest. */
typedef NS_ENUM(NSUInteger, NSRequestUserAttentionType) { NSCriticalRequest = 0, NSInformationalRequest = 1 };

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
@property (strong) NSMenu *windowsMenu;
@property (strong) NSMenu *servicesMenu;
@property (strong) NSMenu *helpMenu;
- (NSModalResponse)runModalForWindow:(NSWindow *)window;
- (void)stopModal;
- (void)stopModalWithCode:(NSModalResponse)returnCode;
- (void)abortModal;
@property (readonly, strong) NSWindow *modalWindow;
- (NSModalSession)beginModalSessionForWindow:(NSWindow *)window;
- (NSModalResponse)runModalSession:(NSModalSession)session;
- (void)endModalSession:(NSModalSession)session;
- (NSInteger)requestUserAttention:(NSRequestUserAttentionType)requestType;
- (void)replyToApplicationShouldTerminate:(BOOL)shouldTerminate;
- (void)hideOtherApplications:(id)sender;
- (void)unhideAllApplications:(id)sender;
- (void)arrangeInFront:(id)sender;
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
APPKIT_EXTERN NSRunLoopMode const NSModalPanelRunLoopMode;
APPKIT_EXTERN NSRunLoopMode const NSEventTrackingRunLoopMode;
__END_DECLS
#endif
