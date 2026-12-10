/* macbox compat -- AppKit API that Darling's AppKit lacks, built on API it has.
 * SPDX-License-Identifier: MIT OR Apache-2.0
 * Written from scratch for macbox (clean room: no Apple or Darling code).
 * Auto Layout and NSStackView live in MacboxCompatLayout.m. */
#import <AppKit/AppKit.h>
#import <objc/runtime.h>

/* Darling has NSAffineTransform; the SDK does not declare it, so declare the
 * three messages used here privately. */
@interface NSAffineTransform : NSObject
+ (NSAffineTransform *)transform;
- (void)translateXBy:(CGFloat)x yBy:(CGFloat)y;
- (void)scaleXBy:(CGFloat)x yBy:(CGFloat)y;
- (void)concat;
@end

/* ------------------------------------------------------------ NSTextField */
@implementation NSTextField (MacboxCompat)
static void mbx_configureLabel(NSTextField *f, BOOL wraps) {
    f.editable = NO;
    f.selectable = wraps;
    f.bezeled = NO;
    f.bordered = NO;
    f.drawsBackground = NO;
    f.font = [NSFont systemFontOfSize:[NSFont systemFontSize]];
    f.textColor = [NSColor labelColor];
    [[f cell] setWraps:wraps];
    [[f cell] setLineBreakMode:wraps ? NSLineBreakByWordWrapping : NSLineBreakByClipping];
}
+ (instancetype)labelWithString:(NSString *)stringValue {
    NSTextField *f = [[self alloc] initWithFrame:NSZeroRect];
    mbx_configureLabel(f, NO);
    f.stringValue = stringValue ?: @"";
    [f sizeToFit];
    return f;
}
+ (instancetype)wrappingLabelWithString:(NSString *)stringValue {
    NSTextField *f = [[self alloc] initWithFrame:NSZeroRect];
    mbx_configureLabel(f, YES);
    f.stringValue = stringValue ?: @"";
    [f sizeToFit];
    return f;
}
+ (instancetype)labelWithAttributedString:(NSAttributedString *)attributedStringValue {
    NSTextField *f = [[self alloc] initWithFrame:NSZeroRect];
    mbx_configureLabel(f, NO);
    f.attributedStringValue = attributedStringValue;
    [f sizeToFit];
    return f;
}
+ (instancetype)textFieldWithString:(NSString *)stringValue {
    NSTextField *f = [[self alloc] initWithFrame:NSZeroRect];
    f.editable = YES;
    f.selectable = YES;
    f.bezeled = YES;
    f.drawsBackground = YES;
    f.font = [NSFont systemFontOfSize:[NSFont systemFontSize]];
    f.stringValue = stringValue ?: @"";
    [f sizeToFit];
    NSSize s = f.frame.size;
    if (s.width < 96) s.width = 96;
    [f setFrameSize:s];
    return f;
}
@end

/* --------------------------------------------------------------- NSButton */
@implementation NSButton (MacboxCompat)
static NSButton *mbx_button(Class cls, NSString *title, NSImage *image, id target, SEL action, NSButtonType type) {
    NSButton *b = [[cls alloc] initWithFrame:NSZeroRect];
    [b setButtonType:type];
    if (type == NSButtonTypeMomentaryPushIn) b.bezelStyle = NSBezelStyleRounded;
    b.title = title ?: @"";
    if (image) {
        b.image = image;
        b.imagePosition = title.length ? NSImageLeft : NSImageOnly;
    }
    b.target = target;
    b.action = action;
    [b sizeToFit];
    return b;
}
+ (instancetype)buttonWithTitle:(NSString *)title target:(id)target action:(SEL)action {
    return (id)mbx_button(self, title, nil, target, action, NSButtonTypeMomentaryPushIn);
}
+ (instancetype)buttonWithImage:(NSImage *)image target:(id)target action:(SEL)action {
    return (id)mbx_button(self, @"", image, target, action, NSButtonTypeMomentaryPushIn);
}
+ (instancetype)buttonWithTitle:(NSString *)title image:(NSImage *)image target:(id)target action:(SEL)action {
    return (id)mbx_button(self, title, image, target, action, NSButtonTypeMomentaryPushIn);
}
+ (instancetype)checkboxWithTitle:(NSString *)title target:(id)target action:(SEL)action {
    return (id)mbx_button(self, title, nil, target, action, NSButtonTypeSwitch);
}
+ (instancetype)radioButtonWithTitle:(NSString *)title target:(id)target action:(SEL)action {
    return (id)mbx_button(self, title, nil, target, action, NSButtonTypeRadio);
}
@end

/* --------------------------------------------------------------- NSSlider */
@implementation NSSlider (MacboxCompat)
+ (instancetype)sliderWithTarget:(id)target action:(SEL)action {
    return [self sliderWithValue:0 minValue:0 maxValue:1 target:target action:action];
}
+ (instancetype)sliderWithValue:(double)value minValue:(double)minValue maxValue:(double)maxValue target:(id)target action:(SEL)action {
    NSSlider *s = [[self alloc] initWithFrame:NSMakeRect(0, 0, 96, 21)];
    s.minValue = minValue;
    s.maxValue = maxValue;
    s.doubleValue = value;
    s.target = target;
    s.action = action;
    return s;
}
@end

/* ------------------------------------------------------------ NSImageView */
@implementation NSImageView (MacboxCompat)
+ (instancetype)imageViewWithImage:(NSImage *)image {
    NSSize s = image ? image.size : NSZeroSize;
    NSImageView *v = [[self alloc] initWithFrame:NSMakeRect(0, 0, s.width, s.height)];
    v.image = image;
    v.imageScaling = NSImageScaleProportionallyUpOrDown;
    v.editable = NO;
    return v;
}
@end

/* ---------------------------------------------------------------- NSImage */
@implementation NSImage (MacboxCompat)
+ (instancetype)imageWithSize:(NSSize)size flipped:(BOOL)flipped drawingHandler:(BOOL (^)(NSRect dstRect))drawingHandler {
    NSImage *img = [[self alloc] initWithSize:size];
    if (!drawingHandler || size.width <= 0 || size.height <= 0) return img;
    [img lockFocus];
    if (flipped) {
        NSAffineTransform *t = [NSAffineTransform transform];
        [t translateXBy:0 yBy:size.height];
        [t scaleXBy:1 yBy:-1];
        [t concat];
    }
    drawingHandler(NSMakeRect(0, 0, size.width, size.height));
    [img unlockFocus];
    return img;
}
@end

/* ---------------------------------------------------------------- NSColor */
/* Fixed light-appearance sRGB approximations of the system colours. */
#define MBX_RGB(r, g, b) [NSColor colorWithSRGBRed:(r) / 255.0 green:(g) / 255.0 blue:(b) / 255.0 alpha:1]
@implementation NSColor (MacboxCompat)
+ (NSColor *)colorWithHue:(CGFloat)h saturation:(CGFloat)s brightness:(CGFloat)b alpha:(CGFloat)a {
    return [NSColor colorWithCalibratedHue:h saturation:s brightness:b alpha:a];
}
+ (NSColor *)secondaryLabelColor { return [NSColor colorWithCalibratedWhite:0 alpha:0.50]; }
+ (NSColor *)tertiaryLabelColor { return [NSColor colorWithCalibratedWhite:0 alpha:0.26]; }
+ (NSColor *)quaternaryLabelColor { return [NSColor colorWithCalibratedWhite:0 alpha:0.10]; }
+ (NSColor *)placeholderTextColor { return [NSColor colorWithCalibratedWhite:0 alpha:0.25]; }
+ (NSColor *)separatorColor { return [NSColor colorWithCalibratedWhite:0 alpha:0.10]; }
+ (NSColor *)controlAccentColor { return MBX_RGB(0, 122, 255); }
+ (NSColor *)underPageBackgroundColor { return MBX_RGB(150, 150, 150); }
+ (NSColor *)systemRedColor { return MBX_RGB(255, 59, 48); }
+ (NSColor *)systemGreenColor { return MBX_RGB(40, 205, 65); }
+ (NSColor *)systemBlueColor { return MBX_RGB(0, 122, 255); }
+ (NSColor *)systemOrangeColor { return MBX_RGB(255, 149, 0); }
+ (NSColor *)systemYellowColor { return MBX_RGB(255, 204, 0); }
+ (NSColor *)systemBrownColor { return MBX_RGB(162, 132, 94); }
+ (NSColor *)systemPinkColor { return MBX_RGB(255, 45, 85); }
+ (NSColor *)systemPurpleColor { return MBX_RGB(175, 82, 222); }
+ (NSColor *)systemGrayColor { return MBX_RGB(142, 142, 147); }
+ (NSColor *)systemTealColor { return MBX_RGB(89, 173, 196); }
+ (NSColor *)systemIndigoColor { return MBX_RGB(88, 86, 214); }
@end

/* ----------------------------------------------------------------- NSFont */
@implementation NSFont (MacboxCompat)
+ (NSFont *)systemFontOfSize:(CGFloat)size weight:(NSFontWeight)weight {
    return weight >= NSFontWeightSemibold ? [NSFont boldSystemFontOfSize:size] : [NSFont systemFontOfSize:size];
}
+ (NSFont *)monospacedDigitSystemFontOfSize:(CGFloat)size weight:(NSFontWeight)weight {
    return [NSFont systemFontOfSize:size weight:weight];
}
+ (NSFont *)monospacedSystemFontOfSize:(CGFloat)size weight:(NSFontWeight)weight {
    return [NSFont userFixedPitchFontOfSize:size];
}
@end

/* ------------------------------------------------------------ NSTableView */
@implementation NSTableView (MacboxCompat)
- (void)reloadDataForRowIndexes:(NSIndexSet *)rowIndexes columnIndexes:(NSIndexSet *)columnIndexes {
    [self reloadData];
}
- (void)insertRowsAtIndexes:(NSIndexSet *)indexes withAnimation:(NSTableViewAnimationOptions)opts {
    [self noteNumberOfRowsChanged];
    [self reloadData];
}
- (void)removeRowsAtIndexes:(NSIndexSet *)indexes withAnimation:(NSTableViewAnimationOptions)opts {
    [self noteNumberOfRowsChanged];
    [self reloadData];
}
- (void)beginUpdates {
}
- (void)endUpdates {
    [self reloadData];
}
@end

/* ------------------------------------------------------- NSViewController */
static const void *kMBXDidLoad = &kMBXDidLoad;
static IMP gMBXOrigViewGetter;

@implementation NSViewController (MacboxCompat)
- (void)viewDidLoad {
}
@end

/* Darling's -[NSViewController view] loads the view but never sends
 * -viewDidLoad. Wrap it so the first non-nil result triggers viewDidLoad once. */
static id mbx_viewControllerView(id self, SEL _cmd) {
    id v = ((id (*)(id, SEL))gMBXOrigViewGetter)(self, _cmd);
    if (v && !objc_getAssociatedObject(self, kMBXDidLoad)) {
        objc_setAssociatedObject(self, kMBXDidLoad, @YES, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        [(NSViewController *)self viewDidLoad];
    }
    return v;
}

__attribute__((constructor)) static void mbx_installViewControllerHook(void) {
    Method m = class_getInstanceMethod([NSViewController class], @selector(view));
    if (m) gMBXOrigViewGetter = method_setImplementation(m, (IMP)mbx_viewControllerView);
}

/* --------------------------------------------------------------- NSWindow */
static const void *kMBXContentVC = &kMBXContentVC;

@implementation NSWindow (MacboxCompat)
- (NSViewController *)contentViewController {
    return objc_getAssociatedObject(self, kMBXContentVC);
}
- (void)setContentViewController:(NSViewController *)vc {
    objc_setAssociatedObject(self, kMBXContentVC, vc, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    NSView *v = vc.view;
    if (!v) return;
    NSSize s = v.frame.size;
    if (s.width > 0 && s.height > 0) [self setContentSize:s];
    self.contentView = v;
    if (vc.title.length) self.title = vc.title;
}
+ (instancetype)windowWithContentViewController:(NSViewController *)vc {
    NSSize s = vc.view.frame.size;
    if (s.width <= 0 || s.height <= 0) s = NSMakeSize(480, 270);
    NSWindow *w = [[self alloc] initWithContentRect:NSMakeRect(0, 0, s.width, s.height)
                                          styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable |
                                                    NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable
                                            backing:NSBackingStoreBuffered
                                              defer:NO];
    w.contentViewController = vc;
    return w;
}
@end

/* ---------------------------------------------------------- NSTableColumn */
/* Darling's NSTableColumn has no -title/-setTitle:; the title lives in the header cell. */
@implementation NSTableColumn (MacboxCompat)
- (NSString *)title { return [[self headerCell] stringValue]; }
- (void)setTitle:(NSString *)title { [[self headerCell] setStringValue:title ?: @""]; }
@end
