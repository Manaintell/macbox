/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * AppKit attribute names, NSParagraphStyle, NSShadow and string drawing
 * (NSStringDrawing). */
#ifndef _MACBOX_APPKIT_NSATTRIBUTEDSTRING_H
#define _MACBOX_APPKIT_NSATTRIBUTEDSTRING_H
#include <AppKit/AppKitDefines.h>
#include <AppKit/NSControl.h>
@class NSColor;
__BEGIN_DECLS
APPKIT_EXTERN NSAttributedStringKey const NSFontAttributeName;
APPKIT_EXTERN NSAttributedStringKey const NSForegroundColorAttributeName;
APPKIT_EXTERN NSAttributedStringKey const NSBackgroundColorAttributeName;
APPKIT_EXTERN NSAttributedStringKey const NSParagraphStyleAttributeName;
APPKIT_EXTERN NSAttributedStringKey const NSKernAttributeName;
APPKIT_EXTERN NSAttributedStringKey const NSUnderlineStyleAttributeName;
APPKIT_EXTERN NSAttributedStringKey const NSStrokeColorAttributeName;
APPKIT_EXTERN NSAttributedStringKey const NSLinkAttributeName;
__END_DECLS
typedef NS_OPTIONS(NSInteger, NSUnderlineStyle) {
    NSUnderlineStyleNone = 0x00, NSUnderlineStyleSingle = 0x01, NSUnderlineStyleThick = 0x02,
    NSUnderlineStyleDouble = 0x09
};
typedef NS_OPTIONS(NSInteger, NSStringDrawingOptions) {
    NSStringDrawingUsesLineFragmentOrigin = 1 << 0, NSStringDrawingUsesFontLeading = 1 << 1,
    NSStringDrawingUsesDeviceMetrics = 1 << 3, NSStringDrawingTruncatesLastVisibleLine = 1 << 5
};

@interface NSParagraphStyle : NSObject <NSCopying, NSMutableCopying, NSSecureCoding>
@property (class, readonly, copy) NSParagraphStyle *defaultParagraphStyle;
@property (readonly) NSTextAlignment alignment;
@property (readonly) NSLineBreakMode lineBreakMode;
@property (readonly) CGFloat lineSpacing;
@end
@interface NSMutableParagraphStyle : NSParagraphStyle
@property NSTextAlignment alignment;
@property NSLineBreakMode lineBreakMode;
@property CGFloat lineSpacing;
@end

@interface NSShadow : NSObject <NSCopying, NSSecureCoding>
@property NSSize shadowOffset;
@property CGFloat shadowBlurRadius;
@property (copy) NSColor *shadowColor;
- (void)set;
@end

@interface NSString (NSStringDrawing)
- (NSSize)sizeWithAttributes:(NSDictionary<NSAttributedStringKey, id> *)attrs;
- (void)drawAtPoint:(NSPoint)point withAttributes:(NSDictionary<NSAttributedStringKey, id> *)attrs;
- (void)drawInRect:(NSRect)rect withAttributes:(NSDictionary<NSAttributedStringKey, id> *)attrs;
- (NSRect)boundingRectWithSize:(NSSize)size options:(NSStringDrawingOptions)options attributes:(NSDictionary<NSAttributedStringKey, id> *)attributes;
@end
@interface NSAttributedString (NSStringDrawing)
@property (readonly) NSSize size;
- (void)drawAtPoint:(NSPoint)point;
- (void)drawInRect:(NSRect)rect;
@end
#endif
