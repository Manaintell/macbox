/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0 */
#ifndef _MACBOX_NSFONT_H
#define _MACBOX_NSFONT_H
#include <AppKit/AppKitDefines.h>
typedef CGFloat NSFontWeight;
__BEGIN_DECLS
APPKIT_EXTERN const NSFontWeight NSFontWeightUltraLight;
APPKIT_EXTERN const NSFontWeight NSFontWeightThin;
APPKIT_EXTERN const NSFontWeight NSFontWeightLight;
APPKIT_EXTERN const NSFontWeight NSFontWeightRegular;
APPKIT_EXTERN const NSFontWeight NSFontWeightMedium;
APPKIT_EXTERN const NSFontWeight NSFontWeightSemibold;
APPKIT_EXTERN const NSFontWeight NSFontWeightBold;
APPKIT_EXTERN const NSFontWeight NSFontWeightHeavy;
APPKIT_EXTERN const NSFontWeight NSFontWeightBlack;
__END_DECLS
@interface NSFont : NSObject <NSCopying, NSSecureCoding>
+ (NSFont *)fontWithName:(NSString *)fontName size:(CGFloat)fontSize;
+ (NSFont *)systemFontOfSize:(CGFloat)fontSize;
+ (NSFont *)boldSystemFontOfSize:(CGFloat)fontSize;
+ (NSFont *)userFontOfSize:(CGFloat)fontSize;
+ (NSFont *)userFixedPitchFontOfSize:(CGFloat)fontSize;
+ (NSFont *)labelFontOfSize:(CGFloat)fontSize;
+ (NSFont *)messageFontOfSize:(CGFloat)fontSize;
+ (NSFont *)controlContentFontOfSize:(CGFloat)fontSize;
+ (NSFont *)menuFontOfSize:(CGFloat)fontSize;
+ (NSFont *)titleBarFontOfSize:(CGFloat)fontSize;
+ (NSFont *)toolTipsFontOfSize:(CGFloat)fontSize;
+ (CGFloat)systemFontSize;
+ (CGFloat)smallSystemFontSize;
+ (CGFloat)labelFontSize;
/* macbox compat: Darling's NSFont has no weight API. Weights >= NSFontWeightSemibold
 * map to the bold system font, others to the regular one.
 * monospacedSystemFontOfSize:weight: returns userFixedPitchFontOfSize:, and
 * monospacedDigitSystemFontOfSize:weight: returns the (proportional) system font. */
+ (NSFont *)systemFontOfSize:(CGFloat)fontSize weight:(NSFontWeight)weight;
+ (NSFont *)monospacedDigitSystemFontOfSize:(CGFloat)fontSize weight:(NSFontWeight)weight;
+ (NSFont *)monospacedSystemFontOfSize:(CGFloat)fontSize weight:(NSFontWeight)weight;
@property (readonly) CGFloat ascender;
@property (readonly) CGFloat descender;
@property (readonly) CGFloat capHeight;
@property (readonly) CGFloat xHeight;
@property (readonly) CGFloat leading;
@property (readonly, getter=isFixedPitch) BOOL fixedPitch;
@property (readonly, copy) NSString *fontName;
@property (readonly) CGFloat pointSize;
@property (readonly, copy) NSString *familyName;
@property (readonly, copy) NSString *displayName;
@end
#endif
