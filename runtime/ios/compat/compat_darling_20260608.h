// Version-skew shim: Darling HEAD UIKit (0f49f030, 2026-12-10) compiled against the AppKit of the
// v0.1.20260608 debs (June 2026). Only needed because the debs predate UIKit; a HEAD build of
// Darling would presumably not need it (not verified). Pulled in with -include for the UIKit sources only.
#import <AppKit/NSText.h>
#import <AppKit/NSScreen.h>
#ifndef NSTextAlignmentLeft
#define NSTextAlignmentLeft NSLeftTextAlignment
#define NSTextAlignmentCenter NSCenterTextAlignment
#define NSTextAlignmentRight NSRightTextAlignment
#endif
@interface NSScreen (MacboxCompat20260608)
- (CGFloat)backingScaleFactor;
@end
