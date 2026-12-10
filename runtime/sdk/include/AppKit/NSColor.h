/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0 */
#ifndef _MACBOX_NSCOLOR_H
#define _MACBOX_NSCOLOR_H
#include <AppKit/AppKitDefines.h>
@interface NSColor : NSObject <NSCopying, NSSecureCoding>
+ (NSColor *)colorWithCalibratedRed:(CGFloat)red green:(CGFloat)green blue:(CGFloat)blue alpha:(CGFloat)alpha;
+ (NSColor *)colorWithDeviceRed:(CGFloat)red green:(CGFloat)green blue:(CGFloat)blue alpha:(CGFloat)alpha;
+ (NSColor *)colorWithSRGBRed:(CGFloat)red green:(CGFloat)green blue:(CGFloat)blue alpha:(CGFloat)alpha;
+ (NSColor *)colorWithCalibratedWhite:(CGFloat)white alpha:(CGFloat)alpha;
+ (NSColor *)colorWithDeviceWhite:(CGFloat)white alpha:(CGFloat)alpha;
@property (class, readonly, strong) NSColor *blackColor;
@property (class, readonly, strong) NSColor *darkGrayColor;
@property (class, readonly, strong) NSColor *lightGrayColor;
@property (class, readonly, strong) NSColor *whiteColor;
@property (class, readonly, strong) NSColor *grayColor;
@property (class, readonly, strong) NSColor *redColor;
@property (class, readonly, strong) NSColor *greenColor;
@property (class, readonly, strong) NSColor *blueColor;
@property (class, readonly, strong) NSColor *cyanColor;
@property (class, readonly, strong) NSColor *yellowColor;
@property (class, readonly, strong) NSColor *magentaColor;
@property (class, readonly, strong) NSColor *orangeColor;
@property (class, readonly, strong) NSColor *purpleColor;
@property (class, readonly, strong) NSColor *brownColor;
@property (class, readonly, strong) NSColor *clearColor;
@property (class, readonly, strong) NSColor *controlTextColor;
@property (class, readonly, strong) NSColor *textColor;
@property (class, readonly, strong) NSColor *textBackgroundColor;
@property (class, readonly, strong) NSColor *windowBackgroundColor;
@property (class, readonly, strong) NSColor *controlColor;
- (void)set;
- (void)setFill;
- (void)setStroke;
- (NSColor *)colorWithAlphaComponent:(CGFloat)alpha;
@property (readonly) CGFloat redComponent;
@property (readonly) CGFloat greenComponent;
@property (readonly) CGFloat blueComponent;
@property (readonly) CGFloat alphaComponent;
- (void)getRed:(CGFloat *)red green:(CGFloat *)green blue:(CGFloat *)blue alpha:(CGFloat *)alpha;
@end
#endif
