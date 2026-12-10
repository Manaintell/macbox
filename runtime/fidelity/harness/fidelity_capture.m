/* fidelity_capture.m - linked into every fidelity test app, on macOS and on Linux/Darling.
 * SPDX-License-Identifier: MIT OR Apache-2.0
 *
 * The app sources stay untouched (NotesApp.m, appkit_window.m and the galleries in ../apps):
 * this file adds a constructor that waits for NSApplicationDidFinishLaunchingNotification (or,
 * for apps that never post it before [NSApp run], for the first run-loop turn), then after
 * $FIDELITY_DELAY seconds (default 1.5) writes, for the frontmost titled window:
 *
 *   $FIDELITY_OUT.json   window frame size, content rect and every control's frame, all in
 *                        top-left-origin points of the whole window (frame view) - the same
 *                        coordinate system as an X11 window grab of an undecorated window.
 *   $FIDELITY_OUT.png    (only when compiled with -DFIDELITY_NATIVE_RENDER, i.e. on a Mac)
 *                        the window's frame view rendered offscreen at 1x into an sRGB bitmap
 *                        with -cacheDisplayInRect:toBitmapImageRep: - no screen-recording
 *                        permission needed.
 *
 * Then it exits when $FIDELITY_EXIT=1 (the Linux harness grabs the X window itself and kills
 * the app, so it leaves FIDELITY_EXIT unset there).
 *
 * $FIDELITY_APPEARANCE=dark|light sets NSApp.appearance where NSAppearance works (macOS); the
 * macbox theme on Darling reads MACBOX_APPEARANCE / AppleInterfaceStyle instead.
 *
 * Only API that Darling's AppKit implements is used on the shared path; anything else is
 * looked up dynamically.
 */
#import <AppKit/AppKit.h>
#import "fidelity_compat.h"
#import <objc/runtime.h>
#import <objc/message.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int g_done;

static NSString *jsonEscape(NSString *s) {
    if (!s) return @"";
    NSMutableString *o = [NSMutableString string];
    for (NSUInteger i = 0; i < [s length]; i++) {
        unichar c = [s characterAtIndex:i];
        if (c == '"' || c == '\\') [o appendFormat:@"\\%C", c];
        else if (c == '\n') [o appendString:@"\\n"];
        else if (c < 0x20) [o appendFormat:@"\\u%04x", c];
        else [o appendFormat:@"%C", c];
    }
    return o;
}

static NSString *textOf(NSView *v) {
    if ([v respondsToSelector:@selector(title)] && [v isKindOfClass:[NSButton class]])
        return [(NSButton *)v title];
    if ([v isKindOfClass:[NSControl class]]) {
        @try { return [(NSControl *)v stringValue]; } @catch (id e) { return @""; }
    }
    return @"";
}

/* Direct leaf controls only: recurse into plain container views, stop at controls. */
static void collect(NSView *v, NSView *frameView, CGFloat H, NSMutableArray *out) {
    for (NSView *s in [v subviews]) {
        NSRect r = [s convertRect:[s bounds] toView:nil]; /* window base coords (bottom-left) */
        NSString *cls = NSStringFromClass([s class]);
        BOOL isControl = [s isKindOfClass:[NSControl class]];
        NSString *e = [NSString stringWithFormat:
            @"{\"class\":\"%@\",\"text\":\"%@\",\"x\":%.1f,\"y\":%.1f,\"w\":%.1f,\"h\":%.1f}",
            jsonEscape(cls), jsonEscape(textOf(s)), r.origin.x, H - (r.origin.y + r.size.height),
            r.size.width, r.size.height];
        [out addObject:e];
        if (!isControl) collect(s, frameView, H, out);
    }
}

#ifdef FIDELITY_NATIVE_RENDER
/* Two offscreen render paths:
 *  cache (default)  -cacheDisplayInRect:toBitmapImageRep: - what the window shows, except views
 *                   that macOS 26 composites with layers: legacy NSScrollers come out blank.
 *  pdf              -dataWithPDFInsideRect: rasterized - scrollers are drawn, but the title bar
 *                   lights, focus rings and materials are not.
 *  hybrid           cache render, with the rectangle of every NSScroller taken from the pdf render.
 * FIDELITY_RENDER selects one (capture-native.sh uses hybrid for apps with scroll views). */
static NSBitmapImageRep *newRep(NSRect b) {
    NSBitmapImageRep *rep = [[NSBitmapImageRep alloc]
        initWithBitmapDataPlanes:NULL pixelsWide:(NSInteger)b.size.width pixelsHigh:(NSInteger)b.size.height
        bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO colorSpaceName:NSCalibratedRGBColorSpace
        bytesPerRow:0 bitsPerPixel:0];
    rep = [rep bitmapImageRepByRetaggingWithColorSpace:[NSColorSpace sRGBColorSpace]];
    [rep setSize:b.size]; /* 1 pixel per point */
    return rep;
}
static NSBitmapImageRep *renderCache(NSView *fv) {
    NSBitmapImageRep *rep = newRep([fv bounds]);
    [fv cacheDisplayInRect:[fv bounds] toBitmapImageRep:rep];
    return rep;
}
static NSBitmapImageRep *renderPDFRep(NSView *fv) {
    NSRect b = [fv bounds];
    NSImage *img = [[NSImage alloc] initWithData:[fv dataWithPDFInsideRect:b]];
    NSBitmapImageRep *rep = newRep(b);
    [NSGraphicsContext saveGraphicsState];
    [NSGraphicsContext setCurrentContext:[NSGraphicsContext graphicsContextWithBitmapImageRep:rep]];
    [img drawInRect:b];
    [NSGraphicsContext restoreGraphicsState];
    return rep;
}
static void scrollerRects(NSView *v, NSView *fv, NSMutableArray *out) {
    for (NSView *s in [v subviews]) {
        if ([s isKindOfClass:[NSScroller class]] && ![s isHidden])
            [out addObject:[NSValue valueWithRect:[s convertRect:[s bounds] toView:fv]]];
        scrollerRects(s, fv, out);
    }
}
static BOOL renderPNG(NSView *fv, NSString *path) {
    const char *mode = getenv("FIDELITY_RENDER");
    NSBitmapImageRep *rep;
    if (mode && !strcmp(mode, "pdf")) rep = renderPDFRep(fv);
    else {
        rep = renderCache(fv);
        if (mode && !strcmp(mode, "hybrid")) {
            NSBitmapImageRep *pdf = renderPDFRep(fv);
            NSMutableArray *rects = [NSMutableArray array];
            scrollerRects(fv, fv, rects);
            NSInteger H = [rep pixelsHigh];
            for (NSValue *val in rects) {
                NSRect r = [val rectValue];   /* frame-view coords (flipped or not) -> pixel rows */
                NSInteger x0 = (NSInteger)floor(r.origin.x), x1 = (NSInteger)ceil(NSMaxX(r));
                NSInteger y0 = [fv isFlipped] ? (NSInteger)floor(r.origin.y) : H - (NSInteger)ceil(NSMaxY(r));
                NSInteger y1 = y0 + (NSInteger)ceil(r.size.height);
                for (NSInteger y = MAX(0, y0); y < MIN(H, y1); y++)
                    for (NSInteger x = MAX(0, x0); x < MIN([rep pixelsWide], x1); x++) {
                        NSUInteger px[4];
                        [pdf getPixel:px atX:x y:y];
                        [rep setPixel:px atX:x y:y];
                    }
            }
        }
    }
    NSData *png = [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
    return [png writeToFile:path atomically:YES];
}
#endif

static NSWindow *pickWindow(void) {
    NSWindow *best = nil;
    for (NSWindow *w in [NSApp windows]) {
        if (![w isVisible]) continue;
        /* FIDELITY_PICK=any: also untitled windows (alert panels); the largest visible one wins */
        if (!([w styleMask] & NSWindowStyleMaskTitled) && !(getenv("FIDELITY_PICK") && *getenv("FIDELITY_PICK"))) continue;
        if (!best || [w frame].size.width * [w frame].size.height >
                         [best frame].size.width * [best frame].size.height) best = w;
    }
    return best;
}

@interface FidelityCapture : NSObject
+ (void)go:(id)unused;
@end

@implementation FidelityCapture
+ (void)go:(id)unused {
    if (g_done++) return;
    const char *out = getenv("FIDELITY_OUT");
    NSWindow *w = pickWindow();
    if (!w) { fprintf(stderr, "fidelity: no titled visible window\n"); if (getenv("FIDELITY_EXIT")) exit(3); return; }
    NSView *fv = [[w contentView] superview];
    NSRect fr = [w frame];
    CGFloat H = fr.size.height;
    NSRect cr = [[w contentView] convertRect:[[w contentView] bounds] toView:nil];
    NSMutableArray *items = [NSMutableArray array];
    collect([w contentView], fv, H, items);
    NSString *appearance = @"";
    if ([NSApp respondsToSelector:@selector(effectiveAppearance)]) {
        id ap = ((id (*)(id, SEL))objc_msgSend)(NSApp, @selector(effectiveAppearance));
        if ([ap respondsToSelector:@selector(name)]) appearance = [ap name];
    }
    NSString *accent = @"";
    id accentColor = nil;
    if ([NSColor respondsToSelector:@selector(controlAccentColor)])
        accentColor = ((id (*)(id, SEL))objc_msgSend)([NSColor class], @selector(controlAccentColor));
    if (accentColor) {
        @try {
            NSColor *c = [accentColor colorUsingColorSpaceName:NSCalibratedRGBColorSpace];
            accent = [NSString stringWithFormat:@"%.3f,%.3f,%.3f", [c redComponent], [c greenComponent], [c blueComponent]];
        } @catch (id e) {}
    }
    NSString *json = [NSString stringWithFormat:
        @"{\"title\":\"%@\",\"frame_w\":%.1f,\"frame_h\":%.1f,"
        @"\"content\":{\"x\":%.1f,\"y\":%.1f,\"w\":%.1f,\"h\":%.1f},"
        @"\"key\":%d,\"appearance\":\"%@\",\"accent\":\"%@\",\"frame_view\":\"%@\",\"items\":[%@]}\n",
        jsonEscape([w title]), fr.size.width, fr.size.height,
        cr.origin.x, H - (cr.origin.y + cr.size.height), cr.size.width, cr.size.height,
        (int)[w isKeyWindow], appearance, accent, NSStringFromClass([fv class]),
        [items componentsJoinedByString:@","]];
    if (out) {
        NSString *base = [NSString stringWithUTF8String:out];
        [json writeToFile:[base stringByAppendingString:@".json"] atomically:YES encoding:NSUTF8StringEncoding error:NULL];
#ifdef FIDELITY_NATIVE_RENDER
        if (!renderPNG(fv, [base stringByAppendingString:@".png"])) fprintf(stderr, "fidelity: png write failed\n");
#endif
    }
    printf("FIDELITY_CAPTURED %s %.0fx%.0f\n", out ? out : "(no FIDELITY_OUT)", fr.size.width, fr.size.height);
    fflush(stdout);
    if (getenv("FIDELITY_EXIT")) exit(0);
}

+ (void)launched:(NSNotification *)n {
    const char *d = getenv("FIDELITY_DELAY");
    double delay = d ? atof(d) : 1.5;
#ifdef FIDELITY_NATIVE_RENDER
    const char *ap = getenv("FIDELITY_APPEARANCE");
    if (ap && [NSApp respondsToSelector:@selector(setAppearance:)]) {
        NSAppearance *a = [NSAppearance appearanceNamed:(strcmp(ap, "dark") == 0) ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua];
        [NSApp setAppearance:a];
    }
    [NSApp activateIgnoringOtherApps:YES];
#endif
    /* also fire inside modal sessions (-[NSAlert runModal]) and menu tracking */
    NSArray *modes = @[ @"kCFRunLoopDefaultMode", @"NSModalPanelRunLoopMode", @"NSEventTrackingRunLoopMode" ];
    ((void (*)(id, SEL, SEL, id, double, id))objc_msgSend)(self, sel_registerName("performSelector:withObject:afterDelay:inModes:"),
                                                           @selector(go:), nil, delay, modes);
}
@end

__attribute__((constructor)) static void fidelity_init(void) {
    if (!getenv("FIDELITY_OUT") && !getenv("FIDELITY_EXIT")) return;
    @autoreleasepool {
        [[NSNotificationCenter defaultCenter] addObserver:[FidelityCapture class]
                                                 selector:@selector(launched:)
                                                     name:NSApplicationDidFinishLaunchingNotification
                                                   object:nil];
    }
}
