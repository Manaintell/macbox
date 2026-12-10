/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0 */
#ifndef _MACBOX_NSGRAPHICS_H
#define _MACBOX_NSGRAPHICS_H
#include <AppKit/AppKitDefines.h>
__BEGIN_DECLS
APPKIT_EXTERN void NSRectFill(NSRect rect);
APPKIT_EXTERN void NSFrameRect(NSRect rect);
APPKIT_EXTERN void NSBeep(void);
__END_DECLS
@interface NSGraphicsContext : NSObject
@property (class, strong) NSGraphicsContext *currentContext;
- (void)flushGraphics;
- (void)saveGraphicsState;
- (void)restoreGraphicsState;
@end
@interface NSBezierPath : NSObject <NSCopying, NSSecureCoding>
+ (NSBezierPath *)bezierPath;
+ (NSBezierPath *)bezierPathWithRect:(NSRect)rect;
+ (NSBezierPath *)bezierPathWithOvalInRect:(NSRect)rect;
+ (NSBezierPath *)bezierPathWithRoundedRect:(NSRect)rect xRadius:(CGFloat)xRadius yRadius:(CGFloat)yRadius;
+ (void)fillRect:(NSRect)rect;
+ (void)strokeRect:(NSRect)rect;
+ (void)strokeLineFromPoint:(NSPoint)point1 toPoint:(NSPoint)point2;
- (void)moveToPoint:(NSPoint)point;
- (void)lineToPoint:(NSPoint)point;
- (void)closePath;
- (void)fill;
- (void)stroke;
@property CGFloat lineWidth;
@end
#endif
