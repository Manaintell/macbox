/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0 */
#ifndef _MACBOX_OBJC_NSOBJCRUNTIME_H
#define _MACBOX_OBJC_NSOBJCRUNTIME_H
#include <objc/objc.h>
typedef long NSInteger;
typedef unsigned long NSUInteger;
#define NSIntegerMax  __LONG_MAX__
#define NSIntegerMin  (-__LONG_MAX__ - 1L)
#define NSUIntegerMax (__LONG_MAX__ * 2UL + 1UL)
#define NS_BUILD_32_LIKE_64 1
#endif
