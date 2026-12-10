/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0 */
#ifndef _MACBOX_FOUNDATION_NSRANGE_H
#define _MACBOX_FOUNDATION_NSRANGE_H
#include <Foundation/NSObjCRuntime.h>
typedef struct _NSRange { NSUInteger location; NSUInteger length; } NSRange;
typedef NSRange *NSRangePointer;
NS_INLINE NSRange NSMakeRange(NSUInteger loc, NSUInteger len) { NSRange r; r.location = loc; r.length = len; return r; }
NS_INLINE NSUInteger NSMaxRange(NSRange r) { return r.location + r.length; }
NS_INLINE BOOL NSLocationInRange(NSUInteger loc, NSRange r) { return (BOOL)(loc - r.location < r.length); }
NS_INLINE BOOL NSEqualRanges(NSRange a, NSRange b) { return (BOOL)(a.location == b.location && a.length == b.length); }
#ifdef __OBJC__
@class NSString;
__BEGIN_DECLS
FOUNDATION_EXPORT NSString *NSStringFromRange(NSRange range);
FOUNDATION_EXPORT NSRange NSRangeFromString(NSString *aString);
FOUNDATION_EXPORT NSRange NSUnionRange(NSRange range1, NSRange range2);
FOUNDATION_EXPORT NSRange NSIntersectionRange(NSRange range1, NSRange range2);
__END_DECLS
#endif
#endif
