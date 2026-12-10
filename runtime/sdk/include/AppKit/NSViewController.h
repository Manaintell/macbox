/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * NSViewController and NSWindowController.
 * Darling's NSViewController never calls -viewDidLoad; the macbox compat library
 * calls it once, the first time -view returns a view. */
#ifndef _MACBOX_NSVIEWCONTROLLER_H
#define _MACBOX_NSVIEWCONTROLLER_H
#include <AppKit/NSResponder.h>
@class NSView, NSWindow, NSBundle;
typedef NSString *NSNibName;
@interface NSViewController : NSResponder
- (instancetype)initWithNibName:(NSNibName)nibNameOrNil bundle:(NSBundle *)nibBundleOrNil;
@property (strong) NSView *view;
- (void)loadView;
- (void)viewDidLoad; /* macbox compat */
@property (copy) NSString *title;
@property (strong) id representedObject;
@property (readonly, copy) NSNibName nibName;
@end

@interface NSWindowController : NSResponder
- (instancetype)initWithWindow:(NSWindow *)window;
- (instancetype)initWithWindowNibName:(NSNibName)windowNibName;
@property (strong) NSWindow *window;
- (void)showWindow:(id)sender;
- (void)windowDidLoad;
- (void)windowWillLoad;
- (void)close;
@property (readonly, getter=isWindowLoaded) BOOL windowLoaded;
@end
#endif
