/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * NSImage, NSImageRep, NSBitmapImageRep.
 * NSCompositingOperation and NSBitmapImageFileType values cross-checked against
 * the headers in darling-cocotron AppKit/include/AppKit. */
#ifndef _MACBOX_NSIMAGE_H
#define _MACBOX_NSIMAGE_H
#include <AppKit/AppKitDefines.h>
@class NSData, NSURL, NSColor;
typedef NSString *NSImageName;
typedef NS_ENUM(NSUInteger, NSCompositingOperation) {
    NSCompositingOperationClear = 0, NSCompositingOperationCopy = 1, NSCompositingOperationSourceOver = 2,
    NSCompositingOperationSourceIn = 3, NSCompositingOperationSourceOut = 4, NSCompositingOperationSourceAtop = 5,
    NSCompositingOperationDestinationOver = 6, NSCompositingOperationDestinationIn = 7,
    NSCompositingOperationDestinationOut = 8, NSCompositingOperationDestinationAtop = 9,
    NSCompositingOperationXOR = 10, NSCompositingOperationPlusDarker = 11,
    NSCompositingOperationPlusLighter = 13
};
#define NSCompositeSourceOver NSCompositingOperationSourceOver
#define NSCompositeCopy NSCompositingOperationCopy
typedef NS_ENUM(NSUInteger, NSBitmapImageFileType) {
    NSBitmapImageFileTypeTIFF = 0, NSBitmapImageFileTypeBMP = 1, NSBitmapImageFileTypeGIF = 2,
    NSBitmapImageFileTypeJPEG = 3, NSBitmapImageFileTypePNG = 4, NSBitmapImageFileTypeJPEG2000 = 5
};
typedef NSString *NSBitmapImageRepPropertyKey;

@interface NSImageRep : NSObject <NSCopying, NSCoding>
@property NSSize size;
@property NSInteger pixelsWide;
@property NSInteger pixelsHigh;
- (BOOL)draw;
- (BOOL)drawInRect:(NSRect)rect;
@end

@interface NSBitmapImageRep : NSImageRep
+ (instancetype)imageRepWithData:(NSData *)data;
- (instancetype)initWithData:(NSData *)data;
- (instancetype)initWithFocusedViewRect:(NSRect)rect;
- (NSData *)representationUsingType:(NSBitmapImageFileType)storageType properties:(NSDictionary<NSBitmapImageRepPropertyKey, id> *)properties;
@end

@interface NSImage : NSObject <NSCopying, NSSecureCoding>
+ (NSImage *)imageNamed:(NSImageName)name;
- (instancetype)initWithSize:(NSSize)size;
- (instancetype)initWithData:(NSData *)data;
- (instancetype)initWithContentsOfFile:(NSString *)fileName;
- (instancetype)initWithContentsOfURL:(NSURL *)url;
/* macbox compat: draws the handler into an NSImage of that size immediately
 * (Darling has no lazy drawing-handler image reps). */
+ (instancetype)imageWithSize:(NSSize)size flipped:(BOOL)drawingHandlerShouldBeCalledWithFlippedContext drawingHandler:(BOOL (^)(NSRect dstRect))drawingHandler;
@property NSSize size;
@property (getter=isTemplate) BOOL template;
@property (readonly, copy) NSArray<NSImageRep *> *representations;
- (void)addRepresentation:(NSImageRep *)imageRep;
- (NSImageName)name;
- (BOOL)setName:(NSImageName)string;
- (void)lockFocus;
- (void)unlockFocus;
- (void)drawAtPoint:(NSPoint)point fromRect:(NSRect)fromRect operation:(NSCompositingOperation)op fraction:(CGFloat)delta;
- (void)drawInRect:(NSRect)rect fromRect:(NSRect)fromRect operation:(NSCompositingOperation)op fraction:(CGFloat)delta;
@property (readonly, copy) NSData *TIFFRepresentation;
@end
#endif
