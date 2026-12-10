/* macbox clean-room SDK -- Foundation umbrella header.
 * SPDX-License-Identifier: MIT OR Apache-2.0
 * Written from scratch for macbox; declares only a verified subset of the
 * public Foundation API, backed at runtime by Darling's Foundation.framework
 * (which re-exports CoreFoundation and libobjc). Link: -framework Foundation. */
#ifndef _MACBOX_FOUNDATION_H
#define _MACBOX_FOUNDATION_H
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <Foundation/NSObjCRuntime.h>
#include <Foundation/NSRange.h>
#include <Foundation/NSGeometry.h>
#ifdef __OBJC__
#include <Foundation/NSObject.h>
#include <Foundation/NSString.h>
#include <Foundation/NSArray.h>
#include <Foundation/NSDictionary.h>
#include <Foundation/NSValue.h>
#include <Foundation/NSData.h>
#include <Foundation/NSError.h>
#include <Foundation/NSAutoreleasePool.h>
#include <Foundation/NSDate.h>
#include <Foundation/NSNotification.h>
#include <Foundation/NSRunLoop.h>
#include <Foundation/NSTimer.h>
#include <Foundation/NSThread.h>
#include <Foundation/NSProcessInfo.h>
#endif
#endif
