/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * With NS_BUILD_32_LIKE_64 the NS geometry types are the CG types. */
#ifndef _MACBOX_FOUNDATION_NSGEOMETRY_H
#define _MACBOX_FOUNDATION_NSGEOMETRY_H
#include <Foundation/NSObjCRuntime.h>
#include <CoreGraphics/CGGeometry.h>
typedef CGPoint NSPoint;
typedef NSPoint *NSPointPointer;
typedef CGSize NSSize;
typedef CGRect NSRect;
typedef NSRect *NSRectPointer;
typedef NS_ENUM(NSUInteger, NSRectEdge) { NSRectEdgeMinX = 0, NSRectEdgeMinY = 1, NSRectEdgeMaxX = 2, NSRectEdgeMaxY = 3 };
typedef struct NSEdgeInsets { CGFloat top, left, bottom, right; } NSEdgeInsets;
NS_INLINE NSPoint NSMakePoint(CGFloat x, CGFloat y) { return CGPointMake(x, y); }
NS_INLINE NSSize NSMakeSize(CGFloat w, CGFloat h) { return CGSizeMake(w, h); }
NS_INLINE NSRect NSMakeRect(CGFloat x, CGFloat y, CGFloat w, CGFloat h) { return CGRectMake(x, y, w, h); }
NS_INLINE CGFloat NSMinX(NSRect r) { return r.origin.x; }
NS_INLINE CGFloat NSMinY(NSRect r) { return r.origin.y; }
NS_INLINE CGFloat NSMaxX(NSRect r) { return r.origin.x + r.size.width; }
NS_INLINE CGFloat NSMaxY(NSRect r) { return r.origin.y + r.size.height; }
NS_INLINE CGFloat NSMidX(NSRect r) { return r.origin.x + r.size.width * (CGFloat)0.5; }
NS_INLINE CGFloat NSMidY(NSRect r) { return r.origin.y + r.size.height * (CGFloat)0.5; }
NS_INLINE CGFloat NSWidth(NSRect r) { return r.size.width; }
NS_INLINE CGFloat NSHeight(NSRect r) { return r.size.height; }
NS_INLINE NSEdgeInsets NSEdgeInsetsMake(CGFloat t, CGFloat l, CGFloat b, CGFloat r) { NSEdgeInsets e; e.top = t; e.left = l; e.bottom = b; e.right = r; return e; }
__BEGIN_DECLS
FOUNDATION_EXPORT const NSPoint NSZeroPoint;
FOUNDATION_EXPORT const NSSize NSZeroSize;
FOUNDATION_EXPORT const NSRect NSZeroRect;
FOUNDATION_EXPORT BOOL NSEqualRects(NSRect a, NSRect b);
FOUNDATION_EXPORT BOOL NSEqualPoints(NSPoint a, NSPoint b);
FOUNDATION_EXPORT BOOL NSPointInRect(NSPoint p, NSRect r);
FOUNDATION_EXPORT NSRect NSInsetRect(NSRect r, CGFloat dX, CGFloat dY);
FOUNDATION_EXPORT NSRect NSOffsetRect(NSRect r, CGFloat dX, CGFloat dY);
FOUNDATION_EXPORT NSRect NSUnionRect(NSRect a, NSRect b);
FOUNDATION_EXPORT NSRect NSIntersectionRect(NSRect a, NSRect b);
#ifdef __OBJC__
@class NSString;
FOUNDATION_EXPORT NSString *NSStringFromPoint(NSPoint p);
FOUNDATION_EXPORT NSString *NSStringFromSize(NSSize s);
FOUNDATION_EXPORT NSString *NSStringFromRect(NSRect r);
FOUNDATION_EXPORT NSRect NSRectFromString(NSString *s);
#endif
__END_DECLS
#endif
