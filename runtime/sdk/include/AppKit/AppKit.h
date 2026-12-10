/* macbox clean-room SDK -- AppKit umbrella header.
 * SPDX-License-Identifier: MIT OR Apache-2.0
 * Written from scratch for macbox. Declares a verified subset of public AppKit
 * API implemented by Darling's AppKit.framework (Cocotron-derived).
 * Link: -framework AppKit (re-exports Foundation + ApplicationServices). */
#ifndef _MACBOX_APPKIT_H
#define _MACBOX_APPKIT_H
#include <Foundation/Foundation.h>
#include <CoreGraphics/CoreGraphics.h>
#ifdef __OBJC__
#include <AppKit/AppKitDefines.h>
#include <AppKit/NSResponder.h>
#include <AppKit/NSEvent.h>
#include <AppKit/NSColor.h>
#include <AppKit/NSFont.h>
#include <AppKit/NSGraphics.h>
#include <AppKit/NSView.h>
#include <AppKit/NSControl.h>
#include <AppKit/NSWindow.h>
#include <AppKit/NSScreen.h>
#include <AppKit/NSMenu.h>
#include <AppKit/NSApplication.h>
#include <AppKit/NSLayoutConstraint.h>
#include <AppKit/NSStackView.h>
#include <AppKit/NSImage.h>
#include <AppKit/NSScrollView.h>
#include <AppKit/NSTableView.h>
#include <AppKit/NSAlert.h>
#include <AppKit/NSViewController.h>
#include <AppKit/NSText.h>
#include <AppKit/NSAttributedString.h>
#endif
#endif
