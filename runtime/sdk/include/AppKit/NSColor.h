/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0 */
#ifndef _MACBOX_NSCOLOR_H
#define _MACBOX_NSCOLOR_H
#include <AppKit/AppKitDefines.h>
@class NSImage;
@interface NSColor : NSObject <NSCopying, NSSecureCoding>
+ (NSColor *)colorWithRed:(CGFloat)red green:(CGFloat)green blue:(CGFloat)blue alpha:(CGFloat)alpha;
+ (NSColor *)colorWithWhite:(CGFloat)white alpha:(CGFloat)alpha;
+ (NSColor *)colorWithCalibratedHue:(CGFloat)hue saturation:(CGFloat)saturation brightness:(CGFloat)brightness alpha:(CGFloat)alpha;
+ (NSColor *)colorWithHue:(CGFloat)hue saturation:(CGFloat)saturation brightness:(CGFloat)brightness alpha:(CGFloat)alpha; /* macbox compat */
+ (NSColor *)colorWithPatternImage:(NSImage *)image;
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
@property (class, readonly, strong) NSColor *labelColor;
@property (class, readonly, strong) NSColor *controlBackgroundColor;
@property (class, readonly, strong) NSColor *selectedControlColor;
@property (class, readonly, strong) NSColor *selectedTextColor;
@property (class, readonly, strong) NSColor *selectedTextBackgroundColor;
@property (class, readonly, strong) NSColor *selectedContentBackgroundColor;
@property (class, readonly, strong) NSColor *gridColor;
@property (class, readonly, strong) NSColor *headerTextColor;
@property (class, readonly, strong) NSColor *disabledControlTextColor;
@property (class, readonly, strong) NSColor *windowFrameColor;
@property (class, readonly, strong) NSColor *highlightColor;
@property (class, readonly, strong) NSColor *shadowColor;
@property (class, readonly, strong) NSColor *keyboardFocusIndicatorColor;
@property (class, readonly, strong) NSColor *linkColor;
@property (class, readonly, copy) NSArray<NSColor *> *controlAlternatingRowBackgroundColors;
/* macbox compat: Darling lacks the 10.10+ semantic and system colours. These
 * return fixed light-appearance sRGB approximations (there is no dark mode). */
@property (class, readonly, strong) NSColor *secondaryLabelColor;
@property (class, readonly, strong) NSColor *tertiaryLabelColor;
@property (class, readonly, strong) NSColor *quaternaryLabelColor;
@property (class, readonly, strong) NSColor *placeholderTextColor;
@property (class, readonly, strong) NSColor *separatorColor;
@property (class, readonly, strong) NSColor *controlAccentColor;
@property (class, readonly, strong) NSColor *underPageBackgroundColor;
@property (class, readonly, strong) NSColor *systemRedColor;
@property (class, readonly, strong) NSColor *systemGreenColor;
@property (class, readonly, strong) NSColor *systemBlueColor;
@property (class, readonly, strong) NSColor *systemOrangeColor;
@property (class, readonly, strong) NSColor *systemYellowColor;
@property (class, readonly, strong) NSColor *systemBrownColor;
@property (class, readonly, strong) NSColor *systemPinkColor;
@property (class, readonly, strong) NSColor *systemPurpleColor;
@property (class, readonly, strong) NSColor *systemGrayColor;
@property (class, readonly, strong) NSColor *systemTealColor;
@property (class, readonly, strong) NSColor *systemIndigoColor;
- (void)set;
- (void)setFill;
- (void)setStroke;
- (NSColor *)colorWithAlphaComponent:(CGFloat)alpha;
- (NSColor *)blendedColorWithFraction:(CGFloat)fraction ofColor:(NSColor *)color;
@property (readonly) CGFloat hueComponent;
@property (readonly) CGFloat saturationComponent;
@property (readonly) CGFloat brightnessComponent;
@property (readonly) CGFloat whiteComponent;
@property (readonly) CGFloat redComponent;
@property (readonly) CGFloat greenComponent;
@property (readonly) CGFloat blueComponent;
@property (readonly) CGFloat alphaComponent;
- (void)getRed:(CGFloat *)red green:(CGFloat *)green blue:(CGFloat *)blue alpha:(CGFloat *)alpha;
@end
#endif
