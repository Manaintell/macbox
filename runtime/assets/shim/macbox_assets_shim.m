/* macbox-assets shim: asset-catalog lookups for Darling.
 * SPDX-License-Identifier: MIT OR Apache-2.0
 *
 * Clean-room. Written against public API documentation only; no Apple or
 * Darling code. Darling's frameworks have no asset-catalog support:
 *   - Darling CoreUI is a stub (CUICatalog forwards every message to a
 *     logging stub), so nothing can read Assets.car;
 *   - Cocotron +[NSImage imageNamed:] only looks for loose files
 *     (-[NSBundle pathForImageResource:]);
 *   - Cocotron NSColor has no +colorNamed:, Darling UIKit's UIImage has no
 *     +imageNamed: and its UIColor no +colorNamed:.
 * (See runtime/assets/README.md for the source references.)
 *
 * `car-extract extract` turns Assets.car into loose files plus
 * <Resources>/macbox-assets/index.plist at install time. This library reads
 * that index and:
 *   - wraps +[NSImage imageNamed:]: original first, then the index (and the
 *     index first when a dark variant exists and dark mode is wanted);
 *   - adds +[NSColor colorNamed:] and +[NSColor colorNamed:bundle:];
 *   - adds +[UIImage imageNamed:], +imageNamed:inBundle:compatibleWithTraitCollection:;
 *   - adds +[UIColor colorNamed:], +colorNamed:inBundle:compatibleWithTraitCollection:.
 * Methods that already exist are wrapped (original first), never replaced.
 *
 * Load it with DYLD_INSERT_LIBRARIES=/path/libmacbox_assets.dylib, or link it.
 * Hooks are installed from a constructor and again whenever an image is added,
 * so it works whether AppKit/UIKit load before or after it.
 *
 * Environment:
 *   MACBOX_APPEARANCE=dark|light   (default: NSUserDefaults AppleInterfaceStyle == "Dark" -> dark)
 *   MACBOX_IDIOM=phone|pad|mac     (default: phone for UIKit, mac for AppKit)
 *   MACBOX_SCALE=1|2|3             (default: UIScreen scale for UIKit, 1 for AppKit)
 *   MACBOX_ASSETS_DEBUG=1          (log lookups to stderr)
 *
 * Build:  runtime/scripts/mac-cc -dynamiclib -fno-objc-arc -framework Foundation \
 *           -o libmacbox_assets.dylib macbox_assets_shim.m
 */
#import <Foundation/Foundation.h>
#include <objc/runtime.h>
#include <objc/message.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>

typedef double MBFloat;            /* CGFloat on 64-bit */
typedef struct { MBFloat w, h; } MBSize;
struct mach_header;
extern void _dyld_register_func_for_add_image(void (*func)(const struct mach_header *mh, intptr_t slide));

static int gDebug = -1;
static void dbg(NSString *fmt, ...) {
    if (gDebug < 0) gDebug = getenv("MACBOX_ASSETS_DEBUG") != NULL;
    if (!gDebug) return;
    va_list ap; va_start(ap, fmt);
    NSString *s = [[[NSString alloc] initWithFormat:fmt arguments:ap] autorelease];
    va_end(ap);
    fprintf(stderr, "macbox-assets: %s\n", [s UTF8String]);
}

/* ---- index ------------------------------------------------------------ */

static NSMutableDictionary *gIndexCache; /* resourcePath -> index dict or NSNull */

static NSDictionary *index_for_bundle(NSBundle *b) {
    if (b == nil) b = [NSBundle mainBundle];
    NSString *res = [b resourcePath];
    if (res == nil) return nil;
    @synchronized ([NSBundle class]) {
        if (gIndexCache == nil) gIndexCache = [[NSMutableDictionary alloc] init];
        id cached = [gIndexCache objectForKey:res];
        if (cached) return cached == [NSNull null] ? nil : cached;
        NSString *p = [res stringByAppendingPathComponent:@"macbox-assets/index.plist"];
        NSDictionary *d = [NSDictionary dictionaryWithContentsOfFile:p];
        [gIndexCache setObject:(d ? (id)d : (id)[NSNull null]) forKey:res];
        dbg(@"index %@: %@", p, d ? @"loaded" : @"absent");
        return d;
    }
}

static NSString *env(const char *k) {
    const char *v = getenv(k);
    return v ? [NSString stringWithUTF8String:v] : nil;
}

static BOOL want_dark(void) {
    NSString *a = env("MACBOX_APPEARANCE");
    if (a) return [a caseInsensitiveCompare:@"dark"] == NSOrderedSame;
    NSString *style = [[NSUserDefaults standardUserDefaults] stringForKey:@"AppleInterfaceStyle"];
    return style && [style caseInsensitiveCompare:@"Dark"] == NSOrderedSame;
}

static NSString *want_idiom(BOOL uikit) {
    NSString *i = env("MACBOX_IDIOM");
    if (i) return i;
    return uikit ? @"phone" : @"mac";
}

static double want_scale(BOOL uikit) {
    NSString *s = env("MACBOX_SCALE");
    if (s) return [s doubleValue];
    if (uikit) {
        Class screen = objc_getClass("UIScreen");
        if (screen && class_getClassMethod(screen, @selector(mainScreen))) {
            id main = ((id (*)(id, SEL))objc_msgSend)((id)screen, @selector(mainScreen));
            if (main && [main respondsToSelector:@selector(scale)]) {
                double sc = ((double (*)(id, SEL))objc_msgSend)(main, @selector(scale));
                if (sc >= 1) return sc;
            }
        }
        return 2;
    }
    return 1;
}

/* Score an index entry's appearance against the wanted one (lower is better). */
static int appearance_rank(NSString *ap, BOOL dark) {
    if (dark) {
        if ([ap isEqualToString:@"dark"]) return 0;
        if ([ap isEqualToString:@"any"]) return 1;
        if ([ap isEqualToString:@"light"]) return 2;
        return 9;
    }
    if ([ap isEqualToString:@"light"]) return 0;
    if ([ap isEqualToString:@"any"]) return 1;
    if ([ap isEqualToString:@"dark"]) return 8;
    return 9;
}

static int idiom_rank(NSString *idiom, NSString *want) {
    if ([idiom isEqualToString:want]) return 0;
    if ([idiom isEqualToString:@"universal"]) return 1;
    if ([want isEqualToString:@"pad"] && [idiom isEqualToString:@"phone"]) return 2; /* iPad runs iPhone assets */
    return 5;
}

/* Pick the best bitmap entry for `name`: appearance, then idiom, then the
 * smallest scale >= wanted (else the largest). */
static NSDictionary *pick_image(NSDictionary *index, NSString *name, BOOL uikit, BOOL *outDarkSpecific) {
    NSArray *list = [[index objectForKey:@"images"] objectForKey:name];
    if (![list isKindOfClass:[NSArray class]] || [list count] == 0) return nil;
    BOOL dark = want_dark();
    NSString *idiom = want_idiom(uikit);
    double scale = want_scale(uikit);
    NSDictionary *best = nil; long bestKey = LONG_MAX;
    for (NSDictionary *e in list) {
        if ([[e objectForKey:@"vector"] boolValue]) continue;
        double s = [[e objectForKey:@"scale"] doubleValue];
        long sk = s >= scale ? (long)((s - scale) * 10) : (long)(1000 + (scale - s) * 10);
        long key = appearance_rank([e objectForKey:@"appearance"], dark) * 1000000L
                 + idiom_rank([e objectForKey:@"idiom"], idiom) * 10000L + sk;
        if (key < bestKey) { bestKey = key; best = e; }
    }
    if (outDarkSpecific) *outDarkSpecific = best && [[best objectForKey:@"appearance"] isEqualToString:@"dark"];
    return best;
}

static BOOL index_has_dark_image(NSDictionary *index, NSString *name) {
    for (NSDictionary *e in [[index objectForKey:@"images"] objectForKey:name])
        if ([[e objectForKey:@"appearance"] isEqualToString:@"dark"]) return YES;
    return NO;
}

static NSArray *pick_color(NSDictionary *index, NSString *name, BOOL uikit) {
    NSDictionary *c = [[index objectForKey:@"colors"] objectForKey:name];
    if (![c isKindOfClass:[NSDictionary class]]) return nil;
    BOOL dark = want_dark();
    NSString *suffix = [NSString stringWithFormat:@"~%@", [want_idiom(uikit) isEqualToString:@"pad"] ? @"ipad" :
                        [want_idiom(uikit) isEqualToString:@"phone"] ? @"iphone" : want_idiom(uikit)];
    NSArray *order = dark ? @[@"dark", @"any", @"light"] : @[@"light", @"any", @"dark"];
    for (NSString *ap in order) {
        NSDictionary *e = [c objectForKey:[ap stringByAppendingString:suffix]];
        if (!e) e = [c objectForKey:ap];
        NSArray *rgba = [e objectForKey:@"srgb"];
        if ([rgba count] == 4) { dbg(@"color %@ -> %@ %@", name, ap, rgba); return rgba; }
    }
    return nil;
}

static NSString *entry_path(NSBundle *b, NSDictionary *e) {
    if (b == nil) b = [NSBundle mainBundle];
    return [[b resourcePath] stringByAppendingPathComponent:[e objectForKey:@"file"]];
}

/* ---- AppKit ----------------------------------------------------------- */

static IMP gOrigNSImageNamed;

static id nsimage_from_index(NSBundle *bundle, NSString *name) {
    NSDictionary *idx = index_for_bundle(bundle);
    NSDictionary *e = pick_image(idx, name, NO, NULL);
    if (!e) return nil;
    Class cls = objc_getClass("NSImage");
    id img = ((id (*)(id, SEL, id))objc_msgSend)(((id (*)(id, SEL))objc_msgSend)((id)cls, @selector(alloc)),
                                                @selector(initWithContentsOfFile:), entry_path(bundle, e));
    if (!img) return nil;
    double s = [[e objectForKey:@"scale"] doubleValue];
    double w = [[e objectForKey:@"width"] doubleValue], h = [[e objectForKey:@"height"] doubleValue];
    if (s > 1 && w > 0) {
        MBSize sz = { w / s, h / s };
        ((void (*)(id, SEL, MBSize))objc_msgSend)(img, @selector(setSize:), sz);
        for (id rep in ((id (*)(id, SEL))objc_msgSend)(img, @selector(representations)))
            if ([rep respondsToSelector:@selector(setSize:)]) ((void (*)(id, SEL, MBSize))objc_msgSend)(rep, @selector(setSize:), sz);
    }
    if ([[e objectForKey:@"template"] boolValue] && [img respondsToSelector:@selector(setTemplate:)])
        ((void (*)(id, SEL, BOOL))objc_msgSend)(img, @selector(setTemplate:), YES);
    if ([img respondsToSelector:@selector(setName:)])
        ((void (*)(id, SEL, id))objc_msgSend)(img, @selector(setName:), name);
    dbg(@"NSImage %@ -> %@ (%@)", name, [e objectForKey:@"file"], [e objectForKey:@"appearance"]);
    return [img autorelease];
}

static id mb_nsimage_named(id self, SEL _cmd, NSString *name) {
    if (name == nil) return nil;
    NSDictionary *idx = index_for_bundle(nil);
    if (idx && want_dark() && index_has_dark_image(idx, name)) {
        id r = nsimage_from_index(nil, name);
        if (r) return r;
    }
    id r = gOrigNSImageNamed ? ((id (*)(id, SEL, id))gOrigNSImageNamed)(self, _cmd, name) : nil;
    if (r) return r;
    return nsimage_from_index(nil, name);
}

static id nscolor_named(NSString *name, NSBundle *bundle) {
    NSArray *c = pick_color(index_for_bundle(bundle), name, NO);
    if (!c) return nil;
    Class cls = objc_getClass("NSColor");
    SEL sel = @selector(colorWithCalibratedRed:green:blue:alpha:);
    if (!class_getClassMethod(cls, sel)) sel = @selector(colorWithRed:green:blue:alpha:);
    return ((id (*)(id, SEL, MBFloat, MBFloat, MBFloat, MBFloat))objc_msgSend)((id)cls, sel,
        [[c objectAtIndex:0] doubleValue], [[c objectAtIndex:1] doubleValue], [[c objectAtIndex:2] doubleValue], [[c objectAtIndex:3] doubleValue]);
}
static IMP gOrigNSColorNamed, gOrigNSColorNamedBundle;
static id mb_nscolor_named(id self, SEL _cmd, NSString *name) {
    id r = gOrigNSColorNamed ? ((id (*)(id, SEL, id))gOrigNSColorNamed)(self, _cmd, name) : nil;
    return r ? r : nscolor_named(name, nil);
}
static id mb_nscolor_named_bundle(id self, SEL _cmd, NSString *name, NSBundle *b) {
    id r = gOrigNSColorNamedBundle ? ((id (*)(id, SEL, id, id))gOrigNSColorNamedBundle)(self, _cmd, name, b) : nil;
    return r ? r : nscolor_named(name, b);
}

/* ---- UIKit ------------------------------------------------------------ */

static id cgimage_for_file(NSString *path) {
    /* NSBitmapImageRep (Cocotron, under Darling's UIKit) -> CGImage. */
    Class rep = objc_getClass("NSBitmapImageRep");
    NSData *d = [NSData dataWithContentsOfFile:path];
    if (!rep || !d) return nil;
    id r = ((id (*)(id, SEL, id))objc_msgSend)((id)rep, @selector(imageRepWithData:), d);
    if (!r || ![r respondsToSelector:@selector(CGImage)]) return nil;
    return ((id (*)(id, SEL))objc_msgSend)(r, @selector(CGImage)); /* CGImageRef, owned by the rep */
}

static id uiimage_named(NSString *name, NSBundle *bundle) {
    NSDictionary *e = pick_image(index_for_bundle(bundle), name, YES, NULL);
    if (!e) return nil;
    id cg = cgimage_for_file(entry_path(bundle, e));
    if (!cg) return nil;
    Class cls = objc_getClass("UIImage");
    id img = ((id (*)(id, SEL, id, MBFloat, long))objc_msgSend)((id)cls, @selector(imageWithCGImage:scale:orientation:),
                                                               cg, [[e objectForKey:@"scale"] doubleValue], 0L);
    if (img && [[e objectForKey:@"template"] boolValue] && [img respondsToSelector:@selector(imageWithRenderingMode:)])
        img = ((id (*)(id, SEL, long))objc_msgSend)(img, @selector(imageWithRenderingMode:), 2L /* AlwaysTemplate */);
    dbg(@"UIImage %@ -> %@ (%@, %@x)", name, [e objectForKey:@"file"], [e objectForKey:@"appearance"], [e objectForKey:@"scale"]);
    return img;
}
static IMP gOrigUIImageNamed, gOrigUIImageNamedBundle;
/* A UIKit that already has imageNamed: (e.g. a loose-file lookup) would return the
 * light file in dark mode, so the index goes first when it has a dark variant. */
static id dark_first(NSString *name, NSBundle *b) {
    if (name == nil || !want_dark()) return nil;
    NSDictionary *idx = index_for_bundle(b);
    return (idx && index_has_dark_image(idx, name)) ? uiimage_named(name, b) : nil;
}
static id mb_uiimage_named(id self, SEL _cmd, NSString *name) {
    id r = dark_first(name, nil);
    if (r) return r;
    r = gOrigUIImageNamed ? ((id (*)(id, SEL, id))gOrigUIImageNamed)(self, _cmd, name) : nil;
    return r ? r : uiimage_named(name, nil);
}
static id mb_uiimage_named_bundle(id self, SEL _cmd, NSString *name, NSBundle *b, id traits) {
    id r = dark_first(name, b);
    if (r) return r;
    r = gOrigUIImageNamedBundle ? ((id (*)(id, SEL, id, id, id))gOrigUIImageNamedBundle)(self, _cmd, name, b, traits) : nil;
    return r ? r : uiimage_named(name, b);
}

static id uicolor_named(NSString *name, NSBundle *bundle) {
    NSArray *c = pick_color(index_for_bundle(bundle), name, YES);
    if (!c) return nil;
    return ((id (*)(id, SEL, MBFloat, MBFloat, MBFloat, MBFloat))objc_msgSend)((id)objc_getClass("UIColor"),
        @selector(colorWithRed:green:blue:alpha:), [[c objectAtIndex:0] doubleValue], [[c objectAtIndex:1] doubleValue],
        [[c objectAtIndex:2] doubleValue], [[c objectAtIndex:3] doubleValue]);
}
static IMP gOrigUIColorNamed, gOrigUIColorNamedBundle;
static id mb_uicolor_named(id self, SEL _cmd, NSString *name) {
    id r = gOrigUIColorNamed ? ((id (*)(id, SEL, id))gOrigUIColorNamed)(self, _cmd, name) : nil;
    return r ? r : uicolor_named(name, nil);
}
static id mb_uicolor_named_bundle(id self, SEL _cmd, NSString *name, NSBundle *b, id traits) {
    id r = gOrigUIColorNamedBundle ? ((id (*)(id, SEL, id, id, id))gOrigUIColorNamedBundle)(self, _cmd, name, b, traits) : nil;
    return r ? r : uicolor_named(name, b);
}

/* ---- installation ----------------------------------------------------- */

/* Add a class method, or wrap the existing one (keeping its IMP in *orig). */
static void hook(Class cls, SEL sel, IMP imp, IMP *orig, const char *types) {
    Class meta = object_getClass((id)cls);
    Method m = class_getClassMethod(cls, sel);
    if (m) {
        if (method_getImplementation(m) == imp) return;
        *orig = method_getImplementation(m);
        /* replace on the metaclass itself (adds an override if inherited) */
        class_replaceMethod(meta, sel, imp, method_getTypeEncoding(m));
        dbg(@"wrapped +[%s %s]", class_getName(cls), sel_getName(sel));
    } else {
        class_addMethod(meta, sel, imp, types);
        dbg(@"added +[%s %s]", class_getName(cls), sel_getName(sel));
    }
}

static int gDone[4];
static void install(void) {
    @autoreleasepool {
        Class c;
        if (!gDone[0] && (c = objc_getClass("NSImage"))) {
            gDone[0] = 1;
            hook(c, @selector(imageNamed:), (IMP)mb_nsimage_named, &gOrigNSImageNamed, "@@:@");
        }
        if (!gDone[1] && (c = objc_getClass("NSColor"))) {
            gDone[1] = 1;
            hook(c, @selector(colorNamed:), (IMP)mb_nscolor_named, &gOrigNSColorNamed, "@@:@");
            hook(c, @selector(colorNamed:bundle:), (IMP)mb_nscolor_named_bundle, &gOrigNSColorNamedBundle, "@@:@@");
        }
        if (!gDone[2] && (c = objc_getClass("UIImage"))) {
            gDone[2] = 1;
            hook(c, @selector(imageNamed:), (IMP)mb_uiimage_named, &gOrigUIImageNamed, "@@:@");
            hook(c, @selector(imageNamed:inBundle:compatibleWithTraitCollection:), (IMP)mb_uiimage_named_bundle,
                 &gOrigUIImageNamedBundle, "@@:@@@");
        }
        if (!gDone[3] && (c = objc_getClass("UIColor"))) {
            gDone[3] = 1;
            hook(c, @selector(colorNamed:), (IMP)mb_uicolor_named, &gOrigUIColorNamed, "@@:@");
            hook(c, @selector(colorNamed:inBundle:compatibleWithTraitCollection:), (IMP)mb_uicolor_named_bundle,
                 &gOrigUIColorNamedBundle, "@@:@@@");
        }
    }
}

static void on_add_image(const struct mach_header *mh, intptr_t slide) {
    (void)mh; (void)slide;
    if (!(gDone[0] && gDone[1] && gDone[2] && gDone[3])) install();
}

__attribute__((constructor)) static void macbox_assets_init(void) {
    install();
    _dyld_register_func_for_add_image(on_add_image); /* also called for already-loaded images */
}

/* For apps that link the shim instead of injecting it. */
void macbox_assets_install(void) { install(); }
