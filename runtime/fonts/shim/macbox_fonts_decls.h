/* macbox_fonts_decls.h - clean-room declarations of the public C API the font/symbol shim and its
 * test apps call. Written from the documented API names and signatures only (no Apple header text).
 * Opaque types are declared as incomplete structs; the shim never looks inside them.
 * SPDX-License-Identifier: MIT OR Apache-2.0 */
#ifndef MACBOX_FONTS_DECLS_H
#define MACBOX_FONTS_DECLS_H
#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>
#import <CoreFoundation/CoreFoundation.h>
#import <Foundation/Foundation.h>
#import <objc/runtime.h>
#import <objc/message.h>
#import <CoreGraphics/CoreGraphics.h>

typedef const struct __CFURL *CFURLRef;
typedef struct __CFError *CFErrorRef;
typedef const struct __CFArray *CFArrayRef;
typedef const struct __CFData *CFDataRef;
typedef const struct __CFDictionary *CFDictionaryRef;
typedef struct CGFont *CGFontRef;
typedef struct CGContext *CGContextRef;
typedef struct CGColorSpace *CGColorSpaceRef;
typedef struct CGDataProvider *CGDataProviderRef;
typedef struct CGImage *CGImageRef;
typedef struct CGPath *CGMutablePathRef;
typedef const struct __CTFont *CTFontRef;
typedef uint16_t CGGlyph;
typedef uint16_t UniChar;
typedef uint32_t CTFontManagerScope;
typedef uint32_t CGBitmapInfo;

enum { kMBImageAlphaPremultipliedLast = 1, kMBImageAlphaPremultipliedFirst = 2, kMBBitmapByteOrder32Little = (2 << 12) };

/* CoreFoundation */
extern CFDataRef CFDataCreate(void *allocator, const uint8_t *bytes, CFIndex length);
extern const uint8_t *CFDataGetBytePtr(CFDataRef);
extern CFIndex CFDataGetLength(CFDataRef);

/* CoreGraphics */
extern CGDataProviderRef CGDataProviderCreateWithCFData(CFDataRef data);
extern CFDataRef CGDataProviderCopyData(CGDataProviderRef provider);
extern void CGDataProviderRelease(CGDataProviderRef provider);
extern CGFontRef CGFontCreateWithDataProvider(CGDataProviderRef provider);
extern CGFontRef CGFontCreateWithFontName(CFStringRef name);
extern CFStringRef CGFontCopyFullName(CGFontRef font);
extern void CGFontRelease(CGFontRef font);
extern CGColorSpaceRef CGColorSpaceCreateDeviceRGB(void);
extern void CGColorSpaceRelease(CGColorSpaceRef space);
extern CGContextRef CGBitmapContextCreate(void *data, size_t width, size_t height, size_t bitsPerComponent,
                                          size_t bytesPerRow, CGColorSpaceRef space, CGBitmapInfo bitmapInfo);
extern CGImageRef CGBitmapContextCreateImage(CGContextRef c);
extern void *CGBitmapContextGetData(CGContextRef c);
extern void CGContextRelease(CGContextRef c);
extern void CGImageRelease(CGImageRef image);
extern size_t CGImageGetWidth(CGImageRef image);
extern size_t CGImageGetHeight(CGImageRef image);
extern void CGContextSetRGBFillColor(CGContextRef c, CGFloat r, CGFloat g, CGFloat b, CGFloat a);
extern void CGContextSetRGBStrokeColor(CGContextRef c, CGFloat r, CGFloat g, CGFloat b, CGFloat a);
extern void CGContextFillRect(CGContextRef c, CGRect rect);
extern void CGContextStrokeRect(CGContextRef c, CGRect rect);
extern void CGContextSetLineWidth(CGContextRef c, CGFloat w);
extern void CGContextSetFont(CGContextRef c, CGFontRef font);
extern void CGContextSetFontSize(CGContextRef c, CGFloat size);
extern void CGContextShowGlyphsAtPoint(CGContextRef c, CGFloat x, CGFloat y, const CGGlyph *glyphs, size_t count);
extern void CGContextDrawImage(CGContextRef c, CGRect rect, CGImageRef image);
extern void CGContextMoveToPoint(CGContextRef c, CGFloat x, CGFloat y);
extern void CGContextAddLineToPoint(CGContextRef c, CGFloat x, CGFloat y);
extern void CGContextStrokePath(CGContextRef c);
extern void CGContextSaveGState(CGContextRef c);
extern void CGContextRestoreGState(CGContextRef c);
extern void CGContextTranslateCTM(CGContextRef c, CGFloat tx, CGFloat ty);
extern void CGContextScaleCTM(CGContextRef c, CGFloat sx, CGFloat sy);

/* CoreText */
extern CTFontRef CTFontCreateWithName(CFStringRef name, CGFloat size, const CGAffineTransform *matrix);
extern CTFontRef CTFontCreateWithGraphicsFont(CGFontRef font, CGFloat size, const CGAffineTransform *matrix, void *attrs);
extern bool CTFontGetGlyphsForCharacters(CTFontRef font, const UniChar *characters, CGGlyph *glyphs, CFIndex count);
extern CFStringRef CTFontCopyFamilyName(CTFontRef font);
extern CFStringRef CTFontCopyPostScriptName(CTFontRef font);
extern bool CTFontManagerRegisterFontsForURL(CFURLRef fontURL, CTFontManagerScope scope, CFErrorRef *error);
extern bool CTFontManagerUnregisterFontsForURL(CFURLRef fontURL, CTFontManagerScope scope, CFErrorRef *error);
extern bool CTFontManagerRegisterGraphicsFont(CGFontRef font, CFErrorRef *error);
extern bool CTFontManagerUnregisterGraphicsFont(CGFontRef font, CFErrorRef *error);
extern CFArrayRef CTFontManagerCopyAvailableFontFamilyNames(void);
extern CFArrayRef CTFontManagerCopyAvailablePostScriptNames(void);
enum { kCTFontManagerScopeNone = 0, kCTFontManagerScopeProcess = 1, kCTFontManagerScopePersistent = 2, kCTFontManagerScopeSession = 3 };

/* objc runtime bits the clean-room SDK does not declare */
extern Ivar class_getInstanceVariable(Class cls, const char *name);

/* dyld / libc bits not in the clean-room SDK */
extern void *dlopen(const char *path, int mode);
extern void *dlsym(void *handle, const char *symbol);
#define MB_RTLD_NOW 0x2
#define MB_RTLD_DEFAULT ((void *)-2)

#endif
