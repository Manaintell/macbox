/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * NSAlert. Values cross-checked against the headers in darling-cocotron
 * AppKit/include/AppKit. */
#ifndef _MACBOX_NSALERT_H
#define _MACBOX_NSALERT_H
#include <AppKit/NSApplication.h>
@class NSButton, NSError, NSImage, NSView, NSWindow;
typedef NS_ENUM(NSUInteger, NSAlertStyle) {
    NSAlertStyleWarning = 0, NSAlertStyleInformational = 1, NSAlertStyleCritical = 2
};
#define NSWarningAlertStyle NSAlertStyleWarning
#define NSInformationalAlertStyle NSAlertStyleInformational
#define NSCriticalAlertStyle NSAlertStyleCritical
static const NSModalResponse NSAlertFirstButtonReturn = 1000;
static const NSModalResponse NSAlertSecondButtonReturn = 1001;
static const NSModalResponse NSAlertThirdButtonReturn = 1002;

@interface NSAlert : NSObject
+ (NSAlert *)alertWithError:(NSError *)error;
@property (copy) NSString *messageText;
@property (copy) NSString *informativeText;
@property NSAlertStyle alertStyle;
@property (strong) NSImage *icon;
@property (strong) NSView *accessoryView;
@property BOOL showsHelp;
@property BOOL showsSuppressionButton;
@property (readonly, strong) NSButton *suppressionButton;
@property (weak) id delegate;
- (NSButton *)addButtonWithTitle:(NSString *)title;
@property (readonly, copy) NSArray<NSButton *> *buttons;
@property (readonly, strong) NSWindow *window;
- (void)layout;
- (NSModalResponse)runModal;
- (void)beginSheetModalForWindow:(NSWindow *)sheetWindow completionHandler:(void (^)(NSModalResponse returnCode))handler;
@end
#endif
