// 11-objc-coregraphics-gui: custom drawing in an NSView subclass with CoreGraphics:
// CGContext paths, fills/strokes, an axial gradient, transforms, a bitmap context rendered
// into a CGImage, and NSString text drawing. Clicking adds a dot (mouseDown: + setNeedsDisplay).
// Prints MACBOX_EVENT lines. Content size 640x420.
#import <Cocoa/Cocoa.h>

static void emit(NSString *s) { printf("MACBOX_EVENT %s\n", s.UTF8String); fflush(stdout); }

@interface CanvasView : NSView
@property (strong) NSMutableArray<NSValue *> *dots;
@property (assign) CGImageRef checker;
@end

@implementation CanvasView
- (instancetype)initWithFrame:(NSRect)r {
    if ((self = [super initWithFrame:r])) {
        _dots = [NSMutableArray array];
        // offscreen bitmap context -> CGImage (8x8 checkerboard, scaled up when drawn)
        CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
        CGContextRef bc = CGBitmapContextCreate(NULL, 8, 8, 8, 32, cs, (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
        for (int y = 0; y < 8; y++)
            for (int x = 0; x < 8; x++) {
                if ((x + y) % 2) CGContextSetRGBFillColor(bc, 0.1, 0.1, 0.1, 1); else CGContextSetRGBFillColor(bc, 0.95, 0.8, 0.2, 1);
                CGContextFillRect(bc, CGRectMake(x, y, 1, 1));
            }
        _checker = CGBitmapContextCreateImage(bc);
        CGContextRelease(bc);
        CGColorSpaceRelease(cs);
    }
    return self;
}
- (BOOL)isFlipped { return NO; }
- (void)drawRect:(NSRect)dirty {
    CGContextRef ctx = [NSGraphicsContext currentContext].CGContext;
    // background gradient
    CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
    CGFloat comps[] = {0.15, 0.35, 0.75, 1.0, 0.85, 0.9, 1.0, 1.0};
    CGFloat locs[] = {0, 1};
    CGGradientRef g = CGGradientCreateWithColorComponents(cs, comps, locs, 2);
    CGContextDrawLinearGradient(ctx, g, CGPointMake(0, 0), CGPointMake(0, self.bounds.size.height), 0);
    CGGradientRelease(g);
    CGColorSpaceRelease(cs);
    // a red filled rect, a green stroked ellipse, a rotated blue star
    CGContextSetRGBFillColor(ctx, 0.9, 0.2, 0.2, 1);
    CGContextFillRect(ctx, CGRectMake(30, 30, 160, 100));
    CGContextSetRGBStrokeColor(ctx, 0.1, 0.7, 0.2, 1);
    CGContextSetLineWidth(ctx, 6);
    CGContextStrokeEllipseInRect(ctx, CGRectMake(230, 30, 160, 100));
    CGContextSaveGState(ctx);
    CGContextTranslateCTM(ctx, 520, 80);
    CGContextRotateCTM(ctx, M_PI / 10);
    CGContextBeginPath(ctx);
    for (int i = 0; i < 10; i++) {
        CGFloat r = (i % 2) ? 25 : 60, a = i * M_PI / 5;
        if (i == 0) CGContextMoveToPoint(ctx, r * sin(a), r * cos(a)); else CGContextAddLineToPoint(ctx, r * sin(a), r * cos(a));
    }
    CGContextClosePath(ctx);
    CGContextSetRGBFillColor(ctx, 0.1, 0.2, 0.8, 1);
    CGContextFillPath(ctx);
    CGContextRestoreGState(ctx);
    // bitmap image, scaled with no interpolation
    CGContextSetInterpolationQuality(ctx, kCGInterpolationNone);
    CGContextDrawImage(ctx, CGRectMake(30, 170, 96, 96), self.checker);
    // text
    NSDictionary *attrs = @{NSFontAttributeName : [NSFont boldSystemFontOfSize:22], NSForegroundColorAttributeName : NSColor.whiteColor};
    [@"CoreGraphics on Darling" drawAtPoint:NSMakePoint(150, 230) withAttributes:attrs];
    NSString *info = [NSString stringWithFormat:@"dots: %lu (click to add)", (unsigned long)self.dots.count];
    [info drawAtPoint:NSMakePoint(150, 195) withAttributes:@{NSFontAttributeName : [NSFont systemFontOfSize:14]}];
    // dots added by clicks
    CGContextSetRGBFillColor(ctx, 1, 0.5, 0, 1);
    for (NSValue *v in self.dots) {
        NSPoint p = v.pointValue;
        CGContextFillEllipseInRect(ctx, CGRectMake(p.x - 8, p.y - 8, 16, 16));
    }
    static int draws = 0;
    if (++draws <= 3 || self.dots.count) emit([NSString stringWithFormat:@"draw n=%d dots=%lu", draws, (unsigned long)self.dots.count]);
}
- (void)mouseDown:(NSEvent *)e {
    NSPoint p = [self convertPoint:e.locationInWindow fromView:nil];
    [self.dots addObject:[NSValue valueWithPoint:p]];
    emit([NSString stringWithFormat:@"click x=%.0f y=%.0f dots=%lu", p.x, p.y, (unsigned long)self.dots.count]);
    [self setNeedsDisplay:YES];
}
@end

@interface AppDelegate : NSObject <NSApplicationDelegate>
@property (strong) NSWindow *window;
@end
@implementation AppDelegate
- (void)applicationDidFinishLaunching:(NSNotification *)n {
    self.window = [[NSWindow alloc] initWithContentRect:NSMakeRect(60, 60, 640, 420)
                                              styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable
                                                backing:NSBackingStoreBuffered defer:NO];
    self.window.title = @"RealApps CoreGraphics";
    self.window.contentView = [[CanvasView alloc] initWithFrame:NSMakeRect(0, 0, 640, 420)];
    [self.window makeKeyAndOrderFront:nil];
    [NSApp activateIgnoringOtherApps:YES];
    emit(@"window-shown title=\"RealApps CoreGraphics\"");
}
@end

int main(int argc, const char *argv[]) {
    @autoreleasepool {
        NSApplication *app = [NSApplication sharedApplication];
        AppDelegate *d = [AppDelegate new];
        app.delegate = d;
        [app setActivationPolicy:NSApplicationActivationPolicyRegular];
        [app run];
    }
    return 0;
}
