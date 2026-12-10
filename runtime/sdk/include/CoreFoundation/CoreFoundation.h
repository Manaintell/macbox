/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * Minimal CoreFoundation surface (Darling's CoreFoundation.framework is
 * re-exported by Foundation). */
#ifndef _MACBOX_COREFOUNDATION_H
#define _MACBOX_COREFOUNDATION_H
#include <_macbox_cdefs.h>
#include <stdbool.h>
typedef const void *CFTypeRef;
typedef const struct __CFString *CFStringRef;
typedef const struct __CFAllocator *CFAllocatorRef;
typedef long CFIndex;
typedef unsigned long CFHashCode;
typedef unsigned long CFTypeID;
typedef double CFTimeInterval;
typedef double CFAbsoluteTime;
typedef unsigned char Boolean;
__BEGIN_DECLS
extern const CFAllocatorRef kCFAllocatorDefault;
CFTypeRef CFRetain(CFTypeRef cf);
void CFRelease(CFTypeRef cf);
CFIndex CFGetRetainCount(CFTypeRef cf);
CFAbsoluteTime CFAbsoluteTimeGetCurrent(void);
CFIndex CFStringGetLength(CFStringRef s);
void CFShow(CFTypeRef obj);
__END_DECLS
#endif
