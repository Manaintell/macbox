/* MacboxTheme.m - a macOS-like appearance layer for Darling's AppKit (Cocotron).
 * SPDX-License-Identifier: MIT OR Apache-2.0
 *
 * Installed as an AppKit "backend" bundle:
 *   /System/Library/Frameworks/AppKit.framework/Versions/C/Resources/Backends/MacboxTheme.backend
 * Cocotron's NSDisplay (AppKit/NSDisplay.m, pinned c8d38d16) loads *every* bundle in that folder
 * before it picks the highest-priority backend (X11, NSPriority 200). This bundle has priority 0
 * and a principal class whose -init returns nil, so it is never chosen as the display backend;
 * loading it runs the constructor below, which replaces the drawing methods of a few AppKit
 * classes. No AppKit binary is modified and no environment variable is needed; deleting the
 * bundle restores stock rendering. MACBOX_THEME=off disables it at run time.
 *
 * What it changes (all values measured from reference renders on macOS 26, see
 * runtime/fidelity/README.md - nothing here is copied from Apple software):
 *   - window chrome: the in-window menu strip (NSMainMenuView, present on every titled window)
 *     becomes a 32 pt title bar with traffic-light buttons and a bold 13 pt title; clicking the
 *     lights closes / miniaturizes / zooms, dragging moves the window, a right click (or
 *     ctrl-click) opens the app's main menu as a pop-up menu (there is no global menu bar).
 *   - system colours (window/control/text backgrounds, label/text colours) for light and dark.
 *   - NSButtonCell: push buttons (all common bezel styles), checkboxes, radio buttons.
 *   - NSPopUpButtonCell, NSSliderCell (linear), NSProgressIndicator (bar), NSTextFieldCell
 *     (bezel, square border, focus ring).
 * Appearance: dark when MACBOX_APPEARANCE=dark or the AppleInterfaceStyle default is "Dark"
 * (the real macOS key, e.g. `app -AppleInterfaceStyle Dark` or `defaults write -g ...`).
 * The system font itself is mapped by fontconfig (runtime/uikit/fonts: Inter, SIL OFL 1.1).
 */
#import <AppKit/AppKit.h>
#import <objc/runtime.h>
#import <objc/message.h>
#include <math.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#ifndef MIN
#define MIN(a, b) ((a) < (b) ? (a) : (b))
#endif
#ifndef MAX
#define MAX(a, b) ((a) > (b) ? (a) : (b))
#endif

/* ---- declarations of AppKit API that Darling implements but macbox's SDK does not list ----
 * Class interfaces are only declared when the SDK lacks the header (runtime/sdk grows); methods
 * are declared in categories, which may repeat SDK declarations harmlessly. */
extern NSString *const NSFontAttributeName;
extern NSString *const NSForegroundColorAttributeName;
@interface NSString (MacboxThemeDecls)
- (NSSize)sizeWithAttributes:(NSDictionary *)attrs;
- (void)drawAtPoint:(NSPoint)point withAttributes:(NSDictionary *)attrs;
@end
@interface NSBezierPath (MacboxThemeDecls)
- (void)appendBezierPathWithRoundedRect:(NSRect)rect xRadius:(CGFloat)xr yRadius:(CGFloat)yr;
@end
#if !__has_include(<AppKit/NSCell.h>)
@interface NSCell : NSObject
@end
#endif
@interface NSCell (MacboxThemeDecls)
- (BOOL)isEnabled;
- (BOOL)isBordered;
- (BOOL)isBezeled;
- (BOOL)isHighlighted;
- (NSInteger)state;
- (NSString *)title;
- (NSString *)stringValue;
- (NSFont *)font;
- (NSView *)controlView;
- (double)doubleValue;
- (double)minValue;
- (double)maxValue;
- (NSInteger)numberOfTickMarks;
- (NSUInteger)bezelStyle;
- (NSImage *)image;
- (NSString *)keyEquivalent;
- (BOOL)pullsDown;
- (NSString *)titleOfSelectedItem;
- (id)itemAtIndex:(NSInteger)i;
- (NSInteger)numberOfItems;
- (void)drawInteriorWithFrame:(NSRect)frame inView:(NSView *)view;
- (BOOL)isVertical;
- (NSInteger)controlSize;
- (id)defaultButtonCell;
- (NSColor *)textColor;
- (void)setTextColor:(NSColor *)c;
- (BOOL)isEditable;
- (BOOL)drawsBackground;
- (NSColor *)backgroundColor;
@end
#if !__has_include(<AppKit/NSImage.h>)
@interface NSImage : NSObject
@end
#endif
@interface NSImage (MacboxThemeDecls)
- (NSString *)name;
@end
@interface NSControl (MacboxThemeDecls)
- (id)currentEditor;
- (id)cell;
@end
@interface NSView (MacboxThemeDecls2)
- (BOOL)isFlipped;
- (void)setNeedsDisplay:(BOOL)flag;
- (NSRect)convertRect:(NSRect)rect toView:(NSView *)view;
@end
@interface NSArray (MacboxThemeDecls)
- (NSArray *)sortedArrayUsingComparator:(NSComparisonResult (^)(id a, id b))cmptr;
@end
@interface NSWindow (MacboxThemeDecls)
- (void)zoom:(id)sender;
- (id)defaultButtonCell;
- (NSPoint)convertBaseToScreen:(NSPoint)p;
@end
@interface NSEvent (MacboxThemeDecls)
- (NSInteger)clickCount;
- (NSInteger)windowNumber;
- (NSPoint)locationInWindow;
- (NSUInteger)type;
- (NSUInteger)modifierFlags;
@end
@interface NSMenu (MacboxThemeDecls)
+ (void)popUpContextMenu:(NSMenu *)menu withEvent:(NSEvent *)event forView:(NSView *)view;
@end
#if !__has_include(<AppKit/NSProgressIndicator.h>)
@interface NSProgressIndicator : NSView
@end
#endif
@interface NSProgressIndicator (MacboxThemeDecls)
- (BOOL)isIndeterminate;
- (double)doubleValue;
- (double)minValue;
- (double)maxValue;
@end

/* round 2 (theme/MacboxControls.m, #included near the end of this file) */
void macbox_drawFieldBezels(NSView *sv);
void macbox_drawScrollViewRings(NSView *sv);
NSRect macbox_tableCellFrame(NSView *view, id cell, NSRect frame);
void macbox_hookX11Display(void);
BOOL macbox_superviewDrawsBezel(NSView *field);
void macbox_applyCorners(NSWindow *w);
void install_round2_fixes(void);
void install_round2_theme(void);
extern double g_xEventTime;
static BOOL g_round2ThemeOn;

/* ------------------------------------------------------------------------- appearance */
static int g_dark = -1;
static BOOL isDark(void) {
    if (g_dark < 0) {
        const char *e = getenv("MACBOX_APPEARANCE");
        if (e) g_dark = strcmp(e, "dark") == 0;
        else {
            /* NSUserDefaults looked up dynamically: macbox's SDK headers do not declare it */
            id ud = ((id (*)(id, SEL))objc_msgSend)((id)NSClassFromString(@"NSUserDefaults"), sel_registerName("standardUserDefaults"));
            NSString *s = ((id (*)(id, SEL, id))objc_msgSend)(ud, sel_registerName("stringForKey:"), @"AppleInterfaceStyle");
            g_dark = s && [s caseInsensitiveCompare:@"Dark"] == NSOrderedSame;
        }
    }
    return g_dark;
}

static NSColor *rgb(unsigned hex) {
    return [NSColor colorWithDeviceRed:((hex >> 16) & 0xff) / 255.0 green:((hex >> 8) & 0xff) / 255.0
                                  blue:(hex & 0xff) / 255.0 alpha:1.0];
}
static NSColor *rgba(unsigned hex, CGFloat a) { return [rgb(hex) colorWithAlphaComponent:a]; }
#define LD(light, dark) rgb(isDark() ? (dark) : (light))

/* Palette, measured from the macOS 26 reference renders in runtime/fidelity/reference.
 * macOS draws control fills, tracks and hairlines as translucent black (light) or white (dark)
 * over whatever is behind them - a button on a custom-coloured window background is tinted, not
 * grey - so those are TL(alpha over light, alpha over dark): the alpha is solved from the opaque
 * value measured on the default window background (white / #1e1e1e). */
#define TL(la, da) (isDark() ? rgba(0xffffff, (da)) : rgba(0x000000, (la)))
#define C_WINDOW_BG      LD(0xffffff, 0x1e1e1e)
#define C_LABEL          LD(0x101010, 0xf5f5f5)
#define C_TEXT           LD(0x262626, 0xdddddd)
#define C_CONTROL_TEXT   LD(0x242424, 0xdfdfdf)
#define C_DISABLED_TEXT  LD(0xb6b6b6, 0x5c5c5c)
#define C_PLACEHOLDER    LD(0xa7a7a7, 0x6c6c6c)
#define C_BUTTON         TL(0.078, 0.080)
#define C_BUTTON_PRESSED TL(0.165, 0.180)
#define C_BUTTON_DIS     TL(0.039, 0.036)
#define C_TOGGLE_OFF     TL(0.098, 0.098)
#define C_TOGGLE_OFF_DIS TL(0.051, 0.049)
#define C_ACCENT         rgb(0x007aff)
#define C_ACCENT_TOGGLE  LD(0x0077f9, 0x067dff)
#define C_ACCENT_DIS     LD(0x8fc2fb, 0x154981)
#define C_FIELD_BORDER   TL(0.090, 0.040)
#define C_TRACK          TL(0.098, 0.098)
#define C_PROGRESS_TRACK TL(0.059, 0.080)
#define C_KNOB           LD(0xffffff, 0xdddddd)
#define C_SEPARATOR      TL(0.098, 0.022)
#define C_TITLE          LD(0x1f1f1f, 0x9a9a9a)
#define C_TITLE_INACTIVE LD(0xa0a0a0, 0x6a6a6a)

/* ------------------------------------------------------------------------- swizzling */
static IMP replace(Class c, SEL s, IMP imp) {
    Method m = class_getInstanceMethod(c, s);
    if (!m) { fprintf(stderr, "macbox-theme: %s has no -%s\n", class_getName(c), sel_getName(s)); return NULL; }
    IMP old = method_getImplementation(m);
    class_replaceMethod(c, s, imp, method_getTypeEncoding(m));
    return old;
}
static IMP replaceClass(Class c, SEL s, IMP imp) {
    Method m = class_getClassMethod(c, s);
    if (!m) { fprintf(stderr, "macbox-theme: %s has no +%s\n", class_getName(c), sel_getName(s)); return NULL; }
    IMP old = method_getImplementation(m);
    class_replaceMethod(object_getClass((id)c), s, imp, method_getTypeEncoding(m));
    return old;
}

/* ------------------------------------------------------------------------- drawing helpers */
static void fillRound(NSRect r, CGFloat radius, NSColor *c) {
    [c setFill];
    [[NSBezierPath bezierPathWithRoundedRect:r xRadius:radius yRadius:radius] fill];
}
/* NSRectFill copies (no blending) in Cocotron; translucent fills go through a path. */
static void fillRectOver(NSRect r, NSColor *c) {
    [c setFill];
    [[NSBezierPath bezierPathWithRect:r] fill];
}
static void frameRectOver(NSRect r, NSColor *c) {
    fillRectOver(NSMakeRect(r.origin.x, r.origin.y, r.size.width, 1), c);
    fillRectOver(NSMakeRect(r.origin.x, NSMaxY(r) - 1, r.size.width, 1), c);
    fillRectOver(NSMakeRect(r.origin.x, r.origin.y + 1, 1, r.size.height - 2), c);
    fillRectOver(NSMakeRect(NSMaxX(r) - 1, r.origin.y + 1, 1, r.size.height - 2), c);
}
static void strokeRound(NSRect r, CGFloat radius, CGFloat width, NSColor *c) {
    [c setStroke];
    NSBezierPath *p = [NSBezierPath bezierPathWithRoundedRect:r xRadius:radius yRadius:radius];
    [p setLineWidth:width];
    [p stroke];
}
static void fillOval(NSRect r, NSColor *c) {
    [c setFill];
    [[NSBezierPath bezierPathWithOvalInRect:r] fill];
}
/* Vertical text placement: Cocotron positions a string by its line box (ascender-descender
 * + leading); the extra `dy` (points, + = down on screen) corrects the optical centre. */
static NSSize textSize(NSString *s, NSFont *f) {
    return [s sizeWithAttributes:@{NSFontAttributeName : f}];
}
static void drawText(NSString *s, NSFont *f, NSColor *c, NSRect r, int align /*0 left 1 center*/, BOOL flipped, CGFloat dy) {
    if (![s length]) return;
    NSDictionary *a = @{NSFontAttributeName : f, NSForegroundColorAttributeName : c};
    NSSize sz = [s sizeWithAttributes:a];
    NSPoint p;
    p.x = align ? floor(NSMidX(r) - sz.width / 2) : r.origin.x;
    p.y = NSMidY(r) - sz.height / 2;
    p.y += flipped ? dy : -dy;
    p.y = round(p.y);
    [s drawAtPoint:p withAttributes:a];
}
static NSRect centeredHeight(NSRect r, CGFloat h) {
    if (r.size.height <= h) return r;
    r.origin.y += floor((r.size.height - h) / 2);
    r.size.height = h;
    return r;
}
static NSFont *fontOr(NSFont *f, CGFloat size) { return f ? f : [NSFont systemFontOfSize:size]; }

/* ------------------------------------------------------------------------- NSColor */
static id c_windowBackground(id self, SEL _cmd) { return C_WINDOW_BG; }
static id c_control(id self, SEL _cmd) { return C_WINDOW_BG; }
static id c_controlBackground(id self, SEL _cmd) { return C_WINDOW_BG; }
static id c_textBackground(id self, SEL _cmd) { return C_WINDOW_BG; }
static id c_controlText(id self, SEL _cmd) { return C_LABEL; }
static id c_text(id self, SEL _cmd) { return C_TEXT; }
static id c_disabledControlText(id self, SEL _cmd) { return C_PLACEHOLDER; }
static id c_selectedTextBackground(id self, SEL _cmd) { return LD(0xb3d7ff, 0x3f638b); }
static id c_keyboardFocus(id self, SEL _cmd) { return rgba(0x007aff, 0.5); }
static id c_alternateSelected(id self, SEL _cmd) { return C_ACCENT; }
static id c_selectedMenuItem(id self, SEL _cmd) { return C_ACCENT; }
static id c_menuBackground(id self, SEL _cmd) { return LD(0xf6f6f6, 0x2b2b2b); }
static id c_menuItemText(id self, SEL _cmd) { return C_LABEL; }
static id c_gridColor(id self, SEL _cmd) { return LD(0xe6e6e6, 0x3a3a3a); }

/* ------------------------------------------------------------------------- title bar */
static const CGFloat kTitleBarHeight = 32;
static const CGFloat kLightDiameter = 14, kLightY = 16, kLightX0 = 16, kLightPitch = 23;

static CGFloat mm_menuHeight(id self, SEL _cmd) { return kTitleBarHeight; }

static NSRect lightRect(int i) {
    return NSMakeRect(kLightX0 + i * kLightPitch - kLightDiameter / 2, kLightY - kLightDiameter / 2,
                      kLightDiameter, kLightDiameter);
}
static BOOL lightEnabled(NSWindow *w, int i) {
    NSUInteger m = [w styleMask];
    if (i == 0) return (m & NSWindowStyleMaskClosable) != 0;
    if (i == 1) return (m & NSWindowStyleMaskMiniaturizable) != 0;
    return (m & NSWindowStyleMaskResizable) != 0;
}

static void mm_drawRect(NSView *self, SEL _cmd, NSRect dirty) {
    NSRect b = [self bounds];          /* NSMainMenuView is flipped: y=0 is the top edge */
    NSWindow *w = [self window];
    [C_WINDOW_BG setFill];
    NSRectFill(b);
    if (isDark()) { [rgb(0x353535) setFill]; NSRectFill(NSMakeRect(0, 0, b.size.width, 1)); }
    fillRectOver(NSMakeRect(0, b.size.height - 1, b.size.width, 1), C_SEPARATOR);

    /* Without a window manager no X window gets focus until it is clicked, so a window also
     * counts as active while the app has no key window at all (macOS: a launched app's window
     * is key). */
    BOOL active = [w isKeyWindow] || [w isMainWindow] || [NSApp keyWindow] == nil;
    if (getenv("MACBOX_THEME_DEBUG"))
        fprintf(stderr, "macbox-theme: titlebar key=%d main=%d appKey=%d active=%d dark=%d bold=%s\n", [w isKeyWindow], [w isMainWindow],
                [NSApp keyWindow] != nil, active, isDark(), [[[NSFont boldSystemFontOfSize:13] fontName] UTF8String]);
    static const unsigned fill[3] = {0xff5c5f, 0xfac800, 0x34c759};
    static const unsigned rimL[3] = {0xff262a, 0xf8b200, 0x00b119};
    static const unsigned rimD[3] = {0xec0b0f, 0xe5a000, 0x00a316};
    for (int i = 0; i < 3; i++) {
        NSRect r = lightRect(i);
        BOOL on = active && lightEnabled(w, i);
        NSColor *rim = on ? rgb(isDark() ? rimD[i] : rimL[i]) : LD(0xcecece, 0x4e4e4e);
        NSColor *body = on ? rgb(fill[i]) : LD(0xdcdcdc, 0x414141);
        fillOval(r, rim);
        fillOval(NSInsetRect(r, 1, 1), body);
    }
    NSString *title = [w title];
    NSFont *f = [NSFont boldSystemFontOfSize:13];
    NSRect tr = NSMakeRect(84, 0, b.size.width - 84 - 8, kTitleBarHeight - 1);
    drawText(title, f, active ? C_TITLE : C_TITLE_INACTIVE, tr, 0, YES, 1);
}

static int lightAt(NSPoint p) {
    for (int i = 0; i < 3; i++) {
        NSRect r = NSInsetRect(lightRect(i), -2, -2);
        if (NSPointInRect(p, r)) return i;
    }
    return -1;
}

#define EV_LEFT_UP 2
#define EV_RIGHT_DOWN 3
#define EV_LEFT_DRAGGED 6
#define MASK_LEFT_UP (1 << 2)
#define MASK_LEFT_DRAGGED (1 << 6)
#define MOD_CONTROL (1 << 18)

static void mm_mouseDown(NSView *self, SEL _cmd, NSEvent *event) {
    NSWindow *w = [self window];
    NSPoint p = [self convertPoint:[event locationInWindow] fromView:nil];
    NSMenu *menu = [NSApp mainMenu];
    if ((([event modifierFlags] & MOD_CONTROL) || [event type] == EV_RIGHT_DOWN) && menu) {
        [NSMenu popUpContextMenu:menu withEvent:event forView:self];
        return;
    }
    int light = lightAt(p);
    if (light >= 0 && lightEnabled(w, light)) {
        NSEvent *e;
        do { e = [w nextEventMatchingMask:MASK_LEFT_UP | MASK_LEFT_DRAGGED]; } while ([e type] != EV_LEFT_UP);
        if (lightAt([self convertPoint:[e locationInWindow] fromView:nil]) != light) return;
        if (light == 0) [w performClose:self];
        else if (light == 1) [w miniaturize:self];
        else [w zoom:self];
        return;
    }
    /* drag the window by its title bar */
    NSPoint origin = [w frame].origin;
    NSPoint first = [w convertBaseToScreen:[event locationInWindow]];
    NSEvent *e = event;
    do {
        e = [w nextEventMatchingMask:MASK_LEFT_UP | MASK_LEFT_DRAGGED];
        NSPoint now = [w convertBaseToScreen:[e locationInWindow]];
        [w setFrameOrigin:NSMakePoint(origin.x + now.x - first.x, origin.y + now.y - first.y)];
    } while ([e type] != EV_LEFT_UP);
}
static void mm_rightMouseDown(NSView *self, SEL _cmd, NSEvent *event) {
    NSMenu *menu = [NSApp mainMenu];
    if (menu) [NSMenu popUpContextMenu:menu withEvent:event forView:self];
}
static void mm_sizeToFit(id self, SEL _cmd) {}

/* Redraw the title bar when the key window changes (lights and title dim when inactive). */
static void (*orig_becomeKey)(id, SEL);
static void (*orig_resignKey)(id, SEL);
static void refreshTitlebar(NSWindow *w) {
    NSView *frameView = [[w contentView] superview];
    Class mm = NSClassFromString(@"NSMainMenuView");
    for (NSView *v in [frameView subviews])
        if ([v isKindOfClass:mm]) [v setNeedsDisplay:YES];
}
static void w_becomeKey(id self, SEL _cmd) { orig_becomeKey(self, _cmd); refreshTitlebar(self); }
static void w_resignKey(id self, SEL _cmd) { orig_resignKey(self, _cmd); refreshTitlebar(self); }

/* ------------------------------------------------------------------------- buttons */
enum { BZ_ROUNDED = 1, BZ_REGULAR_SQUARE = 2, BZ_DISCLOSURE = 5, BZ_SHADOWLESS = 6, BZ_CIRCULAR = 7,
       BZ_TEXTURED_SQUARE = 8, BZ_HELP = 9, BZ_SMALL_SQUARE = 10, BZ_TEXTURED_ROUNDED = 11,
       BZ_ROUND_RECT = 12, BZ_RECESSED = 13, BZ_ROUNDED_DISCLOSURE = 14, BZ_INLINE = 15 };

static void (*orig_buttonDraw)(id, SEL, NSRect, NSView *);
static void (*orig_popupDraw)(id, SEL, NSRect, NSView *);

static BOOL isDefaultButton(id cell, NSView *view) {
    if ([[cell keyEquivalent] isEqualToString:@"\r"]) return YES;
    NSWindow *w = [view window];
    return w && [w respondsToSelector:@selector(defaultButtonCell)] && [w defaultButtonCell] == cell;
}

static void drawToggle(id cell, NSRect frame, NSView *view, BOOL radio) {
    BOOL flipped = [view isFlipped];
    BOOL enabled = [cell isEnabled];
    NSInteger state = [cell state];
    BOOL on = state != 0;
    const CGFloat S = 16;
    NSRect box = NSMakeRect(frame.origin.x, floor(NSMidY(frame) - S / 2), S, S);
    NSColor *fill = on ? (enabled ? C_ACCENT_TOGGLE : C_ACCENT_DIS) : (enabled ? C_TOGGLE_OFF : C_TOGGLE_OFF_DIS);
    if ([cell isHighlighted]) fill = on ? LD(0x0060d0, 0x3d94ff) : LD(0xd0d0d0, 0x4a4a4a);
    if (radio) {
        fillOval(box, fill);
        if (on) fillOval(NSInsetRect(box, 5, 5), LD(0xffffff, 0xffffff));
    } else {
        fillRound(box, 4, fill);
        if (state < 0) {                       /* mixed: a short dash */
            [rgb(0xffffff) setFill];
            NSRectFill(NSMakeRect(box.origin.x + 4.5, NSMidY(box) - 1, 7, 2));
        } else if (on) {                       /* check mark */
            NSBezierPath *p = [NSBezierPath bezierPath];
            CGFloat x = box.origin.x, y = box.origin.y;
            /* points in a 16x16 box, top-left origin */
            NSPoint a = NSMakePoint(4.0, 8.6), m = NSMakePoint(6.8, 11.4), z = NSMakePoint(12.0, 4.6);
            #define P(pt) NSMakePoint(x + (pt).x, flipped ? y + (pt).y : y + S - (pt).y)
            [p moveToPoint:P(a)];
            [p lineToPoint:P(m)];
            [p lineToPoint:P(z)];
            #undef P
            [p setLineWidth:2.0];
            [rgb(0xffffff) setStroke];
            [p stroke];
        }
    }
    NSString *t = [cell title];
    NSRect tr = NSMakeRect(frame.origin.x + S + 6, frame.origin.y, frame.size.width - S - 6, frame.size.height);
    NSColor *tc = enabled ? LD(0x272727, 0xdddddd) : C_DISABLED_TEXT;
    drawText(t, fontOr([cell font], 13), tc, tr, 0, flipped, 0);
}

static void b_drawWithFrame(id self, SEL _cmd, NSRect frame, NSView *view) {
    NSString *imageName = [[self image] name];
    if ([imageName isEqualToString:@"NSSwitch"]) { drawToggle(self, frame, view, NO); return; }
    if ([imageName isEqualToString:@"NSRadioButton"]) { drawToggle(self, frame, view, YES); return; }
    if (![self isBordered] || ([self image] && [[self title] length] == 0)) {
        orig_buttonDraw(self, _cmd, frame, view);
        return;
    }
    BOOL flipped = [view isFlipped];
    BOOL enabled = [self isEnabled];
    BOOL pressed = [self isHighlighted];
    BOOL def = enabled && isDefaultButton(self, view);
    NSUInteger style = [self bezelStyle];
    NSFont *font = fontOr([self font], 13);
    NSColor *fill = !enabled ? C_BUTTON_DIS : pressed ? C_BUTTON_PRESSED : C_BUTTON;
    NSColor *text = enabled ? C_CONTROL_TEXT : C_DISABLED_TEXT;
    NSRect bezel = frame;
    CGFloat radius = 6;
    switch (style) {
    case BZ_REGULAR_SQUARE:
        fillRound(bezel, 6, fill);
        break;
    case BZ_SHADOWLESS:
    case BZ_SMALL_SQUARE: {
        fillRound(bezel, 0, style == BZ_SHADOWLESS ? TL(0.039, 0.116) : TL(0.027, 0.133));
        frameRectOver(bezel, TL(0.31, 0.21));
        font = [NSFont boldSystemFontOfSize:[font pointSize]];
        break;
    }
    case BZ_TEXTURED_ROUNDED:
    case BZ_TEXTURED_SQUARE:
        bezel = NSInsetRect(centeredHeight(frame, 20), 1, 0);
        [TL(0.05, 0.049) setStroke];
        { NSBezierPath *bp = [NSBezierPath bezierPathWithRoundedRect:NSInsetRect(bezel, 0.5, 0.5) xRadius:4 yRadius:4]; [bp setLineWidth:1]; [bp stroke]; }
        if (pressed) fillRound(NSInsetRect(bezel, 1, 1), 3, C_BUTTON_PRESSED);
        text = enabled ? LD(0x343434, 0xc7c7c7) : C_DISABLED_TEXT;
        drawText([self title], font, text, bezel, 1, flipped, -2);   /* sits 2 pt high in its bezel */
        return;
    case BZ_INLINE:
        fillRound(bezel, bezel.size.height / 2, TL(0.047, 0.049));
        font = [NSFont boldSystemFontOfSize:11];
        text = enabled ? LD(0x7a7a7a, 0x9e9e9e) : C_DISABLED_TEXT;
        break;
    case BZ_HELP: {
        CGFloat d = MIN(24, MIN(frame.size.width, frame.size.height));
        bezel = NSMakeRect(floor(NSMidX(frame) - d / 2), floor(NSMidY(frame) - d / 2), d, d);
        fillOval(bezel, fill);
        drawText(@"?", [NSFont systemFontOfSize:15], text, bezel, 1, flipped, 0);
        return;
    }
    case BZ_CIRCULAR: {
        CGFloat d = MIN(frame.size.width, frame.size.height);
        bezel = NSMakeRect(floor(NSMidX(frame) - d / 2), floor(NSMidY(frame) - d / 2), d, d);
        fillOval(bezel, fill);
        break;
    }
    case BZ_ROUND_RECT:
    case BZ_RECESSED:
        bezel = centeredHeight(frame, 24);
        fillRound(bezel, radius, fill);
        break;
    case BZ_DISCLOSURE:
    case BZ_ROUNDED_DISCLOSURE:
        orig_buttonDraw(self, _cmd, frame, view);
        return;
    case BZ_ROUNDED:
    default:
        bezel = centeredHeight(frame, 24);
        if (def) { fill = pressed ? rgb(0x0062cc) : C_ACCENT; text = rgb(0xffffff); }
        fillRound(bezel, radius, fill);
        break;
    }
    drawText([self title], font, text, bezel, 1, flipped, 0);
}

/* Pop-up and pull-down buttons. */
static void drawChevron(NSRect r, BOOL flipped, BOOL upDown, NSColor *c) {
    /* r: an 8 x 12 box; strokes in top-left coordinates */
    NSBezierPath *p = [NSBezierPath bezierPath];
    #define P(px, py) NSMakePoint(r.origin.x + (px), flipped ? r.origin.y + (py) : NSMaxY(r) - (py))
    if (upDown) {
        [p moveToPoint:P(0.5, 4.5)]; [p lineToPoint:P(3.5, 1.5)]; [p lineToPoint:P(6.5, 4.5)];
        [p moveToPoint:P(0.5, 7.5)]; [p lineToPoint:P(3.5, 10.5)]; [p lineToPoint:P(6.5, 7.5)];
    } else {
        [p moveToPoint:P(0.5, 4.5)]; [p lineToPoint:P(3.5, 7.5)]; [p lineToPoint:P(6.5, 4.5)];
    }
    #undef P
    [p setLineWidth:1.3];
    [c setStroke];
    [p stroke];
}
static void pop_drawWithFrame(id self, SEL _cmd, NSRect frame, NSView *view) {
    BOOL flipped = [view isFlipped];
    BOOL enabled = [self isEnabled];
    NSRect bezel = centeredHeight(NSInsetRect(frame, 0, 1), 24);
    fillRound(bezel, 6, !enabled ? C_BUTTON_DIS : [self isHighlighted] ? C_BUTTON_PRESSED : C_BUTTON);
    NSString *t = nil;
    if ([self pullsDown]) t = [self numberOfItems] ? [[self itemAtIndex:0] title] : @"";
    else t = [self titleOfSelectedItem];
    NSColor *tc = enabled ? C_CONTROL_TEXT : C_DISABLED_TEXT;
    NSRect tr = NSMakeRect(bezel.origin.x + 12, bezel.origin.y, bezel.size.width - 34, bezel.size.height);
    drawText(t ? t : @"", fontOr([self font], 13), tc, tr, 0, flipped, 0);
    NSRect cr = NSMakeRect(NSMaxX(bezel) - 18, floor(NSMidY(bezel) - 6), 7, 12);
    drawChevron(cr, flipped, ![self pullsDown], tc);
}

/* ------------------------------------------------------------------------- slider */
static void (*orig_sliderDraw)(id, SEL, NSRect, NSView *);
static void s_drawWithFrame(id self, SEL _cmd, NSRect frame, NSView *view) {
    if (frame.size.height > frame.size.width) { orig_sliderDraw(self, _cmd, frame, view); return; }
    BOOL flipped = [view isFlipped];
    BOOL enabled = [self isEnabled];
    NSInteger ticks = [self numberOfTickMarks];
    double mn = [self minValue], mx = [self maxValue], v = [self doubleValue];
    double pct = mx > mn ? (v - mn) / (mx - mn) : 0;
    pct = pct < 0 ? 0 : pct > 1 ? 1 : pct;
    const CGFloat KW = 24, KH = 20, TH = 6, INSET = 10;
    /* track centre 0.5 pt above the frame centre, tick marks (2x2) 6.5 pt below it */
    CGFloat cyTop = frame.size.height / 2 - 0.5;                                   /* from top */
    CGFloat cy = flipped ? frame.origin.y + cyTop : NSMaxY(frame) - cyTop;
    NSRect track = NSMakeRect(frame.origin.x, cy - TH / 2, frame.size.width, TH);
    fillRound(track, TH / 2, C_TRACK);
    CGFloat kx = frame.origin.x + INSET + pct * (frame.size.width - 2 * INSET);
    NSRect filled = NSMakeRect(frame.origin.x, track.origin.y, kx - frame.origin.x, TH);
    fillRound(filled, TH / 2, enabled ? C_ACCENT_TOGGLE : C_ACCENT_DIS);
    if (ticks > 1) {
        NSColor *tick = TL(0.2, 0.25);
        CGFloat tyTop = cyTop + 6.5;
        CGFloat ty = flipped ? frame.origin.y + tyTop : NSMaxY(frame) - tyTop - 2;
        for (NSInteger i = 0; i < ticks; i++) {
            CGFloat x = frame.origin.x + INSET + (frame.size.width - 2 * INSET) * i / (ticks - 1);
            fillRectOver(NSMakeRect(floor(x) - 1, ty, 2, 2), tick);
        }
    }
    NSRect knob = NSMakeRect(round(kx - KW / 2), round(cy - KH / 2), KW, KH);
    fillRound(NSOffsetRect(knob, 0, flipped ? 0.5 : -0.5), KH / 2, rgba(0x000000, isDark() ? 0.30 : 0.07));
    fillRound(NSInsetRect(knob, 0.5, 0.5), KH / 2 - 0.5, [self isHighlighted] ? LD(0xf0f0f0, 0xffffff) : C_KNOB);
}

/* ------------------------------------------------------------------------- progress */
static void (*orig_progressDraw)(id, SEL, NSRect);
static void p_drawRect(NSProgressIndicator *self, SEL _cmd, NSRect dirty) {
    if ([self isIndeterminate]) { orig_progressDraw(self, _cmd, dirty); return; }
    NSRect b = [self bounds];
    const CGFloat H = 8;
    NSRect track = NSMakeRect(b.origin.x, floor(NSMidY(b) - H / 2), b.size.width, H);
    fillRound(track, H / 2, C_PROGRESS_TRACK);
    double mn = [self minValue], mx = [self maxValue], v = [self doubleValue];
    double pct = mx > mn ? (v - mn) / (mx - mn) : 0;
    pct = pct < 0 ? 0 : pct > 1 ? 1 : pct;
    if (pct > 0) {
        NSRect f = track;
        f.size.width = MAX(H, round(track.size.width * pct));
        fillRound(f, H / 2, C_ACCENT);
    }
}

/* ------------------------------------------------------------------------- text fields */
static void (*orig_textFieldDraw)(id, SEL, NSRect, NSView *);
static BOOL isEditing(NSView *view) {
    return [view respondsToSelector:@selector(currentEditor)] && [(NSControl *)view currentEditor] != nil;
}
static void tf_drawWithFrame(id self, SEL _cmd, NSRect frame, NSView *view) {
    BOOL bezeled = [self isBezeled], bordered = [self isBordered];
    if (getenv("MACBOX_THEME_DEBUG") && atoi(getenv("MACBOX_THEME_DEBUG")) > 1)
        fprintf(stderr, "macbox-theme: field '%s' bezeled=%d editing=%d\n", [[self stringValue] UTF8String], bezeled, isEditing(view));
    /* Cocotron draws a field with no explicit text colour in black (no foreground attribute):
     * use the label colour for static text and the text colour for editable fields. */
    BOOL setColor = [self textColor] == nil;
    if (setColor) [self setTextColor:([self isEditable] || bezeled) ? C_TEXT : C_LABEL];
    if (bezeled) {
        /* macOS draws this bezel 1 pt outside the frame. A view cannot draw outside its bounds,
         * so the superview draws it (MacboxControls.m) when it is a plain NSView; otherwise it is
         * drawn on the frame edge here. */
        if (!macbox_superviewDrawsBezel(view)) {
            fillRound(frame, 6, C_FIELD_BORDER);
            fillRound(NSInsetRect(frame, 1, 1), 5, C_WINDOW_BG);
        }
    } else if (bordered) {
        [C_WINDOW_BG setFill];
        NSRectFill(frame);
        frameRectOver(frame, LD(0x000000, 0xffffff));
    } else if ([self drawsBackground] && [self backgroundColor]) {
        [[self backgroundColor] setFill];
        NSRectFill(frame);
    }
    /* ask the superview to (re)draw the focus ring outside our frame when editing starts/ends */
    static char kRingKey;
    BOOL editing = isEditing(view);
    NSNumber *was = objc_getAssociatedObject(view, &kRingKey);
    if ((was ? [was boolValue] : NO) != editing) {
        objc_setAssociatedObject(view, &kRingKey, @(editing), OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        [[view superview] setNeedsDisplayInRect:NSInsetRect([view frame], -5, -5)];
    }
    if (!bezeled && !bordered) frame = macbox_tableCellFrame(view, self, frame);
    [self drawInteriorWithFrame:frame inView:view];
    if (setColor) [self setTextColor:nil];
}

/* Text inset inside a bezeled field: macOS starts the text 6 pt from the bezel edge and sits it
 * 1 pt lower than Cocotron's 3 pt inset. Applies to drawing and to the field editor. */
static NSRect (*orig_valueRect)(id, SEL, NSRect);
static NSRect tf_valueRect(id self, SEL _cmd, NSRect r) {
    NSRect v = orig_valueRect(self, _cmd, r);
    BOOL flipped = [[self controlView] isFlipped];
    if ([self isBezeled]) {
        v.origin.x += 3;
        v.size.width -= 6;
        v.origin.y += flipped ? 1 : -1;
    } else if ([self isBordered]) {
        v.origin.x += 2;
        v.size.width -= 4;
        v.origin.y += flipped ? 1 : -1;
    }
    return v;
}

/* Secure fields: macOS draws 6 pt discs on an 8 pt pitch, not the font's small bullet. */
static void (*orig_secureInterior)(id, SEL, NSRect, NSView *);
static void sec_drawInterior(id self, SEL _cmd, NSRect frame, NSView *view) {
    NSUInteger n = [[self stringValue] length];
    if (!n || isEditing(view)) { orig_secureInterior(self, _cmd, frame, view); return; }
    BOOL flipped = [view isFlipped];
    CGFloat cy = NSMidY(frame) + (flipped ? -0.5 : 0.5);
    NSColor *c = [self isEnabled] ? C_TEXT : C_PLACEHOLDER;
    for (NSUInteger i = 0; i < n; i++) {
        NSRect d = NSMakeRect(frame.origin.x + 7 + 8 * i, cy - 3, 6, 6);
        if (NSMaxX(d) > NSMaxX(frame) - 4) break;
        fillOval(d, c);
    }
}

/* Plain NSView -drawRect: (content views, boxes): after the view's own drawing, draw a focus ring
 * around any subview text field that is being edited - outside the field's own bounds, where
 * macOS draws it. */
static void (*orig_viewDrawRect)(id, SEL, NSRect);
static void v_drawRect(NSView *self, SEL _cmd, NSRect dirty) {
    orig_viewDrawRect(self, _cmd, dirty);
    macbox_drawFieldBezels(self);
    macbox_drawScrollViewRings(self);
    Class tfc = NSClassFromString(@"NSTextField");
    for (NSView *sub in [self subviews]) {
        if (![sub isKindOfClass:tfc] || [sub isHidden] || !isEditing(sub)) continue;
        id cell = [(NSControl *)sub cell];
        if (![cell isBezeled]) continue;
        NSRect f = [sub frame];
        strokeRound(NSInsetRect(f, -1.5, -1.5), 7.5, 3.5, rgba(0x007aff, isDark() ? 0.55 : 0.5));
    }
}

/* ------------------------------------------------------------------------- key view */
/* macOS makes the first editable text field of a window that becomes key its first responder
 * (initial key view loop); Cocotron leaves the window itself as first responder. */
static NSView *firstEditableField(NSView *v) {
    Class tfc = NSClassFromString(@"NSTextField");
    NSArray *subs = [[v subviews] sortedArrayUsingComparator:^NSComparisonResult(NSView *a, NSView *b) {
        NSRect fa = [a convertRect:[a bounds] toView:nil], fb = [b convertRect:[b bounds] toView:nil];
        CGFloat ta = NSMaxY(fa), tb = NSMaxY(fb);      /* window coords: larger y = higher */
        if (fabs(ta - tb) > 4) return ta > tb ? NSOrderedAscending : NSOrderedDescending;
        return fa.origin.x < fb.origin.x ? NSOrderedAscending : NSOrderedDescending;
    }];
    for (NSView *s in subs) {
        if ([s isHidden]) continue;
        if ([s isKindOfClass:tfc]) {
            id cell = [(NSControl *)s cell];
            if ([cell isEditable] && [cell isEnabled]) return s;
            continue;
        }
        NSView *f = firstEditableField(s);
        if (f) return f;
    }
    return nil;
}
static void (*orig_makeKeyAndOrderFront)(id, SEL, id);
static void w_makeKeyAndOrderFront(NSWindow *self, SEL _cmd, id sender) {
    orig_makeKeyAndOrderFront(self, _cmd, sender);
    if (g_round2ThemeOn) macbox_applyCorners(self);
    if ([self firstResponder] == (NSResponder *)self) {
        NSView *f = firstEditableField([self contentView]);
        if (f) [self makeFirstResponder:f];
    }
}

/* Placeholder while editing: macOS keeps showing the placeholder of an empty field that has
 * focus; Cocotron's field editor hides it. */
static void (*orig_textViewDrawRect)(id, SEL, NSRect);
BOOL macbox_drawFieldEditorFast(NSView *tv, NSRect dirty);
static void tv_drawRect(NSView *self, SEL _cmd, NSRect dirty) {
    if (!macbox_drawFieldEditorFast(self, dirty)) orig_textViewDrawRect(self, _cmd, dirty);
    NSString *str = ((id (*)(id, SEL))objc_msgSend)(self, sel_registerName("string"));
    if ([str length]) return;
    id del = [self respondsToSelector:sel_registerName("delegate")] ? ((id (*)(id, SEL))objc_msgSend)(self, sel_registerName("delegate")) : nil;
    if (!del || ![del respondsToSelector:sel_registerName("placeholderString")]) return;
    NSString *ph = ((id (*)(id, SEL))objc_msgSend)(del, sel_registerName("placeholderString"));
    if (![ph length]) return;
    NSFont *f = [del respondsToSelector:@selector(font)] ? [(NSControl *)del font] : [NSFont systemFontOfSize:13];
    CGFloat pad = 0;
    id tc = [self respondsToSelector:sel_registerName("textContainer")] ? ((id (*)(id, SEL))objc_msgSend)(self, sel_registerName("textContainer")) : nil;
    if ([tc respondsToSelector:sel_registerName("lineFragmentPadding")])
        pad = ((CGFloat (*)(id, SEL))objc_msgSend)(tc, sel_registerName("lineFragmentPadding"));
    NSDictionary *a = @{NSFontAttributeName : f, NSForegroundColorAttributeName : C_PLACEHOLDER};
    NSRect b = [self bounds];
    NSSize sz = [ph sizeWithAttributes:a];
    CGFloat y = [self isFlipped] ? b.origin.y : NSMaxY(b) - sz.height;
    [ph drawAtPoint:NSMakePoint(b.origin.x + pad, y) withAttributes:a];
}

/* ------------------------------------------------------------------------- fonts */
/* +[NSFont boldSystemFontOfSize:] in Cocotron is convertFont:toHaveTrait:NSBoldFontMask on the
 * system font, whose fontName is the bare family "San Francisco"; NSFontManager does not find
 * that as a typeface and returns the regular font ("convertFont:toHaveTrait: failed").
 * runtime/uikit fixes the same thing inside UIKit.framework (ext/MacboxUIKitFonts.m), which
 * AppKit-only apps never load, so the theme applies the same lookup: pick the face with the
 * wanted style from the family fontconfig resolves for the system font (Inter). */
static IMP orig_boldSystemFont;
static IMP orig_messageFont, orig_userFont;
static NSFont *systemFace(NSString *style, CGFloat size) {
    static NSMutableDictionary *cache;
    if (!cache) cache = [NSMutableDictionary new];
    NSString *name = cache[style];
    if (!name) {
        name = @"";
        Class familyClass = NSClassFromString(@"NSFontFamily");
        /* the unmodified system font (not our wrapper: it may call back into systemFace) */
        NSFont *sys = orig_messageFont ? ((NSFont * (*)(id, SEL, CGFloat))orig_messageFont)([NSFont class], @selector(messageFontOfSize:), size)
                                       : [NSFont systemFontOfSize:size];
        NSString *familyName = [sys fontName];
        id family = nil;
        if (familyClass && familyName && [familyClass respondsToSelector:@selector(fontFamilyWithName:)])
            family = ((id (*)(id, SEL, id))objc_msgSend)(familyClass, @selector(fontFamilyWithName:), familyName);
        NSArray *faces = [family respondsToSelector:@selector(typefaces)] ? ((id (*)(id, SEL))objc_msgSend)(family, @selector(typefaces)) : nil;
        for (id face in faces) {
            NSString *trait = [face respondsToSelector:@selector(traitName)] ? ((id (*)(id, SEL))objc_msgSend)(face, @selector(traitName)) : nil;
            if (trait && [trait caseInsensitiveCompare:style] == NSOrderedSame) {
                name = ((id (*)(id, SEL))objc_msgSend)(face, @selector(name));
                break;
            }
        }
        if (getenv("MACBOX_THEME_DEBUG"))
            fprintf(stderr, "macbox-theme: system face '%s' -> '%s' (%lu faces)\n", [style UTF8String], [name UTF8String], (unsigned long)[faces count]);
        cache[style] = name;
    }
    return [name length] ? [NSFont fontWithName:name size:size] : nil;
}
/* Inter is drawn ~3-7 % larger than the macOS system font at the same point size (taller x- and
 * cap-height, looser tracking at display sizes). These factors bring the rendered ink width and
 * height of the fonts gallery back in line with the reference (fit on runtime/fidelity/apps/
 * gallery_fonts.m; see README). The font's pointSize therefore differs slightly from the size
 * asked for. MACBOX_THEME_FONT_SCALE=off disables the compensation. */
static BOOL g_noScale;
static CGFloat lerp(CGFloat s, CGFloat s0, CGFloat v0, CGFloat s1, CGFloat v1) {
    if (s <= s0) return v0;
    if (s >= s1) return v1;
    return v0 + (v1 - v0) * (s - s0) / (s1 - s0);
}
/* piecewise-linear factor over point size; knots fitted on the fonts gallery */
static CGFloat factor(CGFloat s, const CGFloat (*k)[2], int n) {
    if (s <= k[0][0]) return k[0][1];
    for (int i = 1; i < n; i++)
        if (s <= k[i][0]) return lerp(s, k[i - 1][0], k[i - 1][1], k[i][0], k[i][1]);
    return k[n - 1][1];
}
static const CGFloat kRegular[][2] = {{11, 1.0}, {12, 0.965}, {15, 0.965}, {17, 0.953}, {22, 0.91}};
static const CGFloat kBold[][2] = {{13, 1.0}, {17, 0.984}, {28, 0.95}};
static CGFloat regularSize(CGFloat s) { return g_noScale ? s : s * factor(s, kRegular, 5); }
static CGFloat boldSize(CGFloat s) { return g_noScale ? s : s * factor(s, kBold, 3); }

static IMP orig_messageFont, orig_userFont;
/* Face used for "regular" system text. macOS renders text heavier than FreeType's grayscale
 * antialiasing does for the same weight, so a slightly heavier face of the open font can match
 * it better; MACBOX_THEME_TEXT_FACE overrides (default "Medium"; "Regular" = Cocotron's). */
static NSString *g_textFace;
static NSFont *f_messageFont(id self, SEL _cmd, CGFloat size) {
    if (size <= 0) size = 13;
    if (g_textFace) {
        NSFont *f = systemFace(g_textFace, regularSize(size));
        if (f) return f;
    }
    return ((NSFont * (*)(id, SEL, CGFloat))orig_messageFont)(self, _cmd, regularSize(size));
}
static NSFont *f_userFont(id self, SEL _cmd, CGFloat size) {
    if (size <= 0) size = 13;
    return [NSFont systemFontOfSize:size];
}
static CGFloat f_systemFontSize(id self, SEL _cmd) { return 13; }
static NSFont *f_boldSystemFont(id self, SEL _cmd, CGFloat size) {
    if (size <= 0) size = 13;
    NSFont *f = systemFace(@"Bold", boldSize(size));
    return f ? f : ((NSFont * (*)(id, SEL, CGFloat))orig_boldSystemFont)(self, _cmd, size);
}

/* Colours made with +colorWithCalibratedRed:... are "Generic RGB" (gamma 1.8, Trinitron
 * primaries, D65) on macOS and are converted to the display's sRGB when drawn; Cocotron uses the
 * numbers as device RGB. Convert them to sRGB at creation (matrix and gamma derived from the
 * colour-space definition; it reproduces the reference banner colour exactly). */
static IMP orig_calibratedRGB;
static CGFloat srgbEncode(CGFloat c) {
    c = c < 0 ? 0 : c > 1 ? 1 : c;
    return c <= 0.0031308 ? 12.92 * c : 1.055 * pow(c, 1 / 2.4) - 0.055;
}
static NSColor *f_calibratedRGB(id self, SEL _cmd, CGFloat r, CGFloat g, CGFloat b, CGFloat a) {
    CGFloat lr = pow(r < 0 ? 0 : r, 1.8), lg = pow(g < 0 ? 0 : g, 1.8), lb = pow(b < 0 ? 0 : b, 1.8);
    CGFloat R = 1.0252525 * lr - 0.0265475 * lg + 0.0012951 * lb;
    CGFloat G = 0.0193935 * lr + 0.9480280 * lg + 0.0325785 * lb;
    CGFloat B = -0.0017695 * lr - 0.0014423 * lg + 1.0032119 * lb;
    return ((NSColor * (*)(id, SEL, CGFloat, CGFloat, CGFloat, CGFloat))orig_calibratedRGB)(
        self, _cmd, srgbEncode(R), srgbEncode(G), srgbEncode(B), a);
}

/* ------------------------------------------------------------------------- install */
@interface MacboxThemeBackend : NSObject
@end
@implementation MacboxThemeBackend
- (instancetype)init { return nil; } /* never the display backend */
@end

/* ========================================================================= behaviour fixes
 * Two Cocotron input bugs that make real apps lose typing; installed even when the visual theme
 * is off (MACBOX_APPKIT_FIXES=off disables them). Regression apps: apps/behavior_notes.m.
 *
 * 1. Field editing after -setStringValue: during editing. NSControl -setStringValue: calls
 *    -abortEditing -> -[NSWindow endEditingFor:], which hands first-responder status from the
 *    field editor to the NSTextField itself but leaves it with no field editor. A later click
 *    runs -[NSTextField mouseDown:], whose makeFirstResponder: is skipped ("already first
 *    responder"), so editing never restarts and keys are dropped. macOS keeps the field
 *    editable: a click starts editing again. Fix: a click on an enabled, editable/selectable
 *    field that is first responder without a field editor starts editing first; and
 *    -setStringValue: on a field that was being edited restarts editing (caret at the end), so
 *    typing continues as on macOS.
 * 2. Click counting. X11Display counts every button press less than 1.0 s after the previous one
 *    as the next click, whatever window or position, so fast field/button/field cycles reach
 *    clickCount 5; NSTextView turns that into selection granularity 4 (valid: 0..2) and its
 *    range arithmetic raises "range (-1,0) beyond NSAttributedString bounds" on later keys.
 *    macOS counts a click as a multi-click only for the same button in the same window, within
 *    the double-click interval (0.5 s default) and a few points of the previous click. Fix: the
 *    click count of every mouse event is recomputed that way where events are queued
 *    (-[NSDisplay postEvent:atStart:]); up/drag events carry the count of their down event; and
 *    NSTextView clamps the granularity it derives from clickCount to 0..2.
 * 3. Typing cost grows with the text length. While a field is edited, every keystroke updates the
 *    cell's string value (-textDidChange:) and redisplays the NSTextField, and its cell draws the
 *    whole string again underneath the field editor through Cocotron's string drawer, which runs
 *    -[NSTextStorage processEditing] - a full re-layout - about three times per key (measured with
 *    apps/perf_longtext.m PERF_TRACE=1: 4 ms per call at 1,000 characters, ~15 ms per key; typed
 *    at 12 ms/key the app falls behind and burns a core until the backlog drains - the "spin" of
 *    research/perf/BASELINE.md section 6). macOS does not draw a cell's text while its field
 *    editor is up. Fix: -[NSTextFieldCell drawInteriorWithFrame:inView:] draws nothing while the
 *    control has a field editor (the editor draws the text). */
static const double kDoubleClickInterval = 0.5;
static const CGFloat kDoubleClickDistance = 4.0;
/* runtime functions missing from macbox's objc/runtime.h (present in libobjc) */
extern Ivar class_getInstanceVariable(Class cls, const char *name);
extern ptrdiff_t ivar_getOffset(Ivar v);
static ptrdiff_t g_clickCountOffset = -1;
static void setClickCount(NSEvent *e, NSInteger n) {
    if (g_clickCountOffset < 0) {
        Ivar iv = class_getInstanceVariable(object_getClass(e), "_clickCount");
        g_clickCountOffset = iv ? ivar_getOffset(iv) : 0;
    }
    if (g_clickCountOffset > 0) *(NSInteger *)((char *)(__bridge void *)e + g_clickCountOffset) = n;
}
static void (*orig_postEvent)(id, SEL, NSEvent *, BOOL);
static void d_postEvent(id self, SEL _cmd, NSEvent *e, BOOL atStart) {
    static double lastTime;
    static NSInteger lastWindow = -1, lastCount, lastButtonType;
    static NSPoint lastPoint;
    NSUInteger t = [e type];
    BOOL down = t == 1 || t == 3 || t == 25, upOrDrag = t == 2 || t == 4 || t == 26 || t == 6 || t == 7 || t == 27;
    if (down) {
        macbox_hookX11Display();
        struct timespec ts;
        clock_gettime(CLOCK_MONOTONIC, &ts);
        /* the X server's event time when the event comes from X (round 2), else the clock */
        double now = g_xEventTime >= 0 ? g_xEventTime : ts.tv_sec + ts.tv_nsec / 1e9;
        NSPoint p = [e locationInWindow];
        NSInteger win = [e windowNumber];
        BOOL same = win == lastWindow && t == lastButtonType && now - lastTime <= kDoubleClickInterval &&
                    fabs(p.x - lastPoint.x) <= kDoubleClickDistance && fabs(p.y - lastPoint.y) <= kDoubleClickDistance;
        lastCount = same ? lastCount + 1 : 1;
        lastTime = now; lastWindow = win; lastButtonType = t; lastPoint = p;
        setClickCount(e, lastCount);
    } else if (upOrDrag && [e windowNumber] == lastWindow) {
        setClickCount(e, lastCount);
    }
    orig_postEvent(self, _cmd, e, atStart);
}
static CGFloat d_doubleClickInterval(id self, SEL _cmd) { return kDoubleClickInterval; }

/* NSTextView: granularity = clickCount - 1 must stay a valid NSSelectionGranularity. */
static void (*orig_textViewMouseDown)(id, SEL, NSEvent *);
static void tv_mouseDown(id self, SEL _cmd, NSEvent *e) {
    if ([e clickCount] > 3) setClickCount(e, 3);
    orig_textViewMouseDown(self, _cmd, e);
}

static void (*orig_tfMouseDown)(id, SEL, NSEvent *);
static void tf_mouseDown(NSControl *self, SEL _cmd, NSEvent *e) {
    id cell = [self cell];
    if ([cell isEnabled] && ([cell isEditable] || ((BOOL (*)(id, SEL))objc_msgSend)(cell, @selector(isSelectable))) &&
        [[self window] firstResponder] == (NSResponder *)self && [self currentEditor] == nil)
        ((void (*)(id, SEL, id))objc_msgSend)(self, @selector(selectText:), nil);
    orig_tfMouseDown(self, _cmd, e);
}
static void (*orig_tfSetStringValue)(id, SEL, NSString *);
static void tf_setStringValue(NSControl *self, SEL _cmd, NSString *v) {
    BOOL wasEditing = [self currentEditor] != nil;
    orig_tfSetStringValue(self, _cmd, v);
    if (wasEditing && [self currentEditor] == nil && [[self window] firstResponder] == (NSResponder *)self) {
        ((void (*)(id, SEL, id))objc_msgSend)(self, @selector(selectText:), nil);
        id ed = [self currentEditor];
        if ([ed respondsToSelector:@selector(setSelectedRange:)])
            ((void (*)(id, SEL, NSRange))objc_msgSend)(ed, @selector(setSelectedRange:), NSMakeRange([v length], 0));
    }
}

static void (*orig_tfDrawInterior)(id, SEL, NSRect, NSView *);
static void tf_drawInterior(id self, SEL _cmd, NSRect frame, NSView *view) {
    if ([view respondsToSelector:@selector(currentEditor)] && [(NSControl *)view currentEditor] != nil) return;
    orig_tfDrawInterior(self, _cmd, frame, view);
}

static void install_behavior_fixes(void) {
    const char *off = getenv("MACBOX_APPKIT_FIXES");
    if (off && (!strcmp(off, "off") || !strcmp(off, "0"))) return;
    /* MACBOX_APPKIT_FIXES=editing-only: fix 1 alone (used by linux/behavior-e2e.sh to show that
     * fix 2 is needed once editing works) */
    BOOL clicks = !(off && !strcmp(off, "editing-only"));
    if (clicks) orig_postEvent = (void (*)(id, SEL, NSEvent *, BOOL))replace(NSClassFromString(@"NSDisplay"), @selector(postEvent:atStart:), (IMP)d_postEvent);
    Method dci = class_getInstanceMethod(NSClassFromString(@"NSDisplay"), @selector(doubleClickInterval));
    if (clicks && dci) class_replaceMethod(NSClassFromString(@"NSDisplay"), @selector(doubleClickInterval), (IMP)d_doubleClickInterval, method_getTypeEncoding(dci));
    if (clicks) orig_textViewMouseDown = (void (*)(id, SEL, NSEvent *))replace(NSClassFromString(@"NSTextView"), @selector(mouseDown:), (IMP)tv_mouseDown);
    Class tfc = NSClassFromString(@"NSTextField");
    orig_tfMouseDown = (void (*)(id, SEL, NSEvent *))replace(tfc, @selector(mouseDown:), (IMP)tf_mouseDown);
    orig_tfSetStringValue = (void (*)(id, SEL, NSString *))replace(tfc, @selector(setStringValue:), (IMP)tf_setStringValue);
    if (!(off && !strcmp(off, "no-typing-fix")))
        orig_tfDrawInterior = (void (*)(id, SEL, NSRect, NSView *))replace(NSClassFromString(@"NSTextFieldCell"), @selector(drawInteriorWithFrame:inView:), (IMP)tf_drawInterior);
    if (clicks) install_round2_fixes();
    if (getenv("MACBOX_THEME_DEBUG")) fprintf(stderr, "macbox-theme: behaviour fixes installed\n");
}

#include "MacboxControls.m"

__attribute__((constructor)) static void macbox_theme_install(void) {
    @autoreleasepool { install_behavior_fixes(); }
    const char *off = getenv("MACBOX_THEME");
    if (off && (!strcmp(off, "off") || !strcmp(off, "0"))) return;
    @autoreleasepool {
        Class color = NSClassFromString(@"NSColor");
        replaceClass(color, @selector(windowBackgroundColor), (IMP)c_windowBackground);
        replaceClass(color, @selector(controlColor), (IMP)c_control);
        replaceClass(color, @selector(controlBackgroundColor), (IMP)c_controlBackground);
        replaceClass(color, @selector(textBackgroundColor), (IMP)c_textBackground);
        replaceClass(color, @selector(controlTextColor), (IMP)c_controlText);
        replaceClass(color, @selector(textColor), (IMP)c_text);
        replaceClass(color, @selector(disabledControlTextColor), (IMP)c_disabledControlText);
        replaceClass(color, @selector(selectedTextBackgroundColor), (IMP)c_selectedTextBackground);
        replaceClass(color, @selector(keyboardFocusIndicatorColor), (IMP)c_keyboardFocus);
        replaceClass(color, @selector(alternateSelectedControlColor), (IMP)c_alternateSelected);
        replaceClass(color, @selector(selectedMenuItemColor), (IMP)c_selectedMenuItem);
        replaceClass(color, @selector(menuBackgroundColor), (IMP)c_menuBackground);
        replaceClass(color, @selector(menuItemTextColor), (IMP)c_menuItemText);
        replaceClass(color, @selector(gridColor), (IMP)c_gridColor);

        const char *fs = getenv("MACBOX_THEME_FONT_SCALE");
        g_noScale = fs && (!strcmp(fs, "off") || !strcmp(fs, "0"));
        const char *tface = getenv("MACBOX_THEME_TEXT_FACE");
        /* default Medium: scored better than Regular on every text-heavy app (README) */
        if (!tface) g_textFace = @"Medium";
        else if (strcmp(tface, "Regular")) g_textFace = [NSString stringWithUTF8String:tface];
        Class font = NSClassFromString(@"NSFont");
        orig_boldSystemFont = replaceClass(font, @selector(boldSystemFontOfSize:), (IMP)f_boldSystemFont);
        orig_messageFont = replaceClass(font, @selector(messageFontOfSize:), (IMP)f_messageFont);
        orig_userFont = replaceClass(font, @selector(userFontOfSize:), (IMP)f_userFont);
        replaceClass(font, @selector(systemFontSize), (IMP)f_systemFontSize);
        orig_calibratedRGB = replaceClass(color, @selector(colorWithCalibratedRed:green:blue:alpha:), (IMP)f_calibratedRGB);

        Class mm = NSClassFromString(@"NSMainMenuView");
        replaceClass(mm, @selector(menuHeight), (IMP)mm_menuHeight);
        replace(mm, @selector(drawRect:), (IMP)mm_drawRect);
        replace(mm, @selector(mouseDown:), (IMP)mm_mouseDown);
        class_replaceMethod(mm, @selector(rightMouseDown:), (IMP)mm_rightMouseDown, "v@:@");
        replace(mm, @selector(sizeToFit), (IMP)mm_sizeToFit);

        Class win = NSClassFromString(@"NSWindow");
        orig_becomeKey = (void (*)(id, SEL))replace(win, @selector(becomeKeyWindow), (IMP)w_becomeKey);
        orig_makeKeyAndOrderFront = (void (*)(id, SEL, id))replace(win, @selector(makeKeyAndOrderFront:), (IMP)w_makeKeyAndOrderFront);
        orig_textViewDrawRect = (void (*)(id, SEL, NSRect))replace(NSClassFromString(@"NSTextView"), @selector(drawRect:), (IMP)tv_drawRect);
        orig_resignKey = (void (*)(id, SEL))replace(win, @selector(resignKeyWindow), (IMP)w_resignKey);

        Class bc = NSClassFromString(@"NSButtonCell");
        orig_buttonDraw = (void (*)(id, SEL, NSRect, NSView *))replace(bc, @selector(drawWithFrame:inView:), (IMP)b_drawWithFrame);
        Class pc = NSClassFromString(@"NSPopUpButtonCell");
        orig_popupDraw = (void (*)(id, SEL, NSRect, NSView *))replace(pc, @selector(drawWithFrame:inView:), (IMP)pop_drawWithFrame);
        Class sc = NSClassFromString(@"NSSliderCell");
        orig_sliderDraw = (void (*)(id, SEL, NSRect, NSView *))replace(sc, @selector(drawWithFrame:inView:), (IMP)s_drawWithFrame);
        Class pi = NSClassFromString(@"NSProgressIndicator");
        orig_progressDraw = (void (*)(id, SEL, NSRect))replace(pi, @selector(drawRect:), (IMP)p_drawRect);
        Class tf = NSClassFromString(@"NSTextFieldCell");
        orig_textFieldDraw = (void (*)(id, SEL, NSRect, NSView *))replace(tf, @selector(drawWithFrame:inView:), (IMP)tf_drawWithFrame);
        Class stc = NSClassFromString(@"NSSecureTextFieldCell");
        if (stc) orig_secureInterior = (void (*)(id, SEL, NSRect, NSView *))replace(stc, @selector(drawInteriorWithFrame:inView:), (IMP)sec_drawInterior);
        orig_valueRect = (NSRect (*)(id, SEL, NSRect))replace(tf, @selector(_valueRectForBounds:), (IMP)tf_valueRect);
        orig_viewDrawRect = (void (*)(id, SEL, NSRect))replace(NSClassFromString(@"NSView"), @selector(drawRect:), (IMP)v_drawRect);
        install_round2_theme();
        g_round2ThemeOn = YES;
        if (getenv("MACBOX_THEME_DEBUG")) fprintf(stderr, "macbox-theme: installed (%s)\n", isDark() ? "dark" : "light");
    }
}
