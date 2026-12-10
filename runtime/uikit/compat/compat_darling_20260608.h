// Version-skew shim: Darling HEAD UIKit (0f49f030, 2026-12-10) on the AppKit/CoreGraphics of the
// v0.1.20260608 debs (June 2026; their Cocotron is c8d38d16, 5,217 commits behind the be6c300a
// that HEAD pins). Force-included (-include) into the UIKit sources, and installed as
// <UIKit/MacboxCompat.h> for apps and tests that need the declarations below.
// Delete this directory once the runtime ships a HEAD build of Darling.
#ifndef MACBOX_COMPAT_DARLING_20260608_H
#define MACBOX_COMPAT_DARLING_20260608_H
#import <AppKit/NSText.h>
#import <AppKit/NSScreen.h>
#import <CoreGraphics/CGAffineTransform.h>
#ifndef NSTextAlignmentLeft
#define NSTextAlignmentLeft NSLeftTextAlignment
#define NSTextAlignmentCenter NSCenterTextAlignment
#define NSTextAlignmentRight NSRightTextAlignment
#endif
@interface NSScreen (MacboxCompat20260608)
- (CGFloat)backingScaleFactor;
@end
// Public CoreGraphics API (CGAffineTransform.h on macOS since 10.4). The June Cocotron
// CoreGraphics neither declares nor exports it (llvm-nm -gU on the installed binary); UIKit.framework
// exports this implementation until CoreGraphics does.
#ifdef __cplusplus
extern "C"
#endif
bool CGAffineTransformEqualToTransform(CGAffineTransform t1, CGAffineTransform t2);
#endif
