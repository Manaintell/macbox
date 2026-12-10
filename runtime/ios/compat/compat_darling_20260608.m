// Runtime half of the version-skew shim: the June 2026 AppKit (Cocotron) has no
// -[NSScreen backingScaleFactor] (checked with strings on the installed AppKit binary).
#import "compat_darling_20260608.h"
@implementation NSScreen (MacboxCompat20260608)
- (CGFloat)backingScaleFactor { return 1.0; }
@end
