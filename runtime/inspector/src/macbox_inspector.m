/* libmacbox_inspector.dylib -- in-process UI inspector for AppKit apps running under Darling.
 * SPDX-License-Identifier: MIT OR Apache-2.0
 *
 * Inject with DYLD_INSERT_LIBRARIES. On load, a constructor starts one background thread that
 * serves newline-delimited JSON requests on a unix socket (MACBOX_INSPECTOR_SOCKET) and/or a
 * loopback TCP port (MACBOX_INSPECTOR_TCP_PORT). Each request hops to the main thread
 * (-performSelectorOnMainThread:withObject:waitUntilDone:modes:), walks
 * NSApp.windows -> contentView -> subviews, and answers with a tree shaped like
 * macbox_core::UiNode. Frames are in X11 root-window pixels (top-left origin), the same space
 * xdotool uses. Actions: press (performClick:), set_value (setStringValue:), focus
 * (makeFirstResponder:). The protocol is documented in runtime/inspector/INTEGRATION.md.
 *
 * The dylib links Foundation only. AppKit classes are looked up at run time with
 * NSClassFromString, so injecting it into a non-GUI tool does not load AppKit. */
#import <Foundation/Foundation.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <pthread.h>
#include <errno.h>
#include <time.h>
#include <fcntl.h>
#include "inspector_decls.h"

#define MBI_VERSION "1"
#define MBI_MAX_REQ (1 << 20)
#define MBI_MAX_DEPTH 64

static int g_verbose;

static double mono_now(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (double)ts.tv_sec + (double)ts.tv_nsec / 1e9;
}
static double g_main_timeout = 5.0;

static void logf_(const char *fmt, ...) __printflike(1, 2);
static void logf_(const char *fmt, ...) {
    if (!g_verbose) return;
    va_list ap;
    va_start(ap, fmt);
    fprintf(stderr, "macbox-inspector[%d]: ", (int)getpid());
    vfprintf(stderr, fmt, ap);
    fprintf(stderr, "\n");
    fflush(stderr);
    va_end(ap);
}

/* ------------------------------------------------------------------ JSON output */

typedef struct { char *p; size_t n, cap; } sbuf;

static void sb_put(sbuf *b, const char *s, size_t n) {
    if (b->n + n + 1 > b->cap) {
        size_t c = b->cap ? b->cap : 4096;
        while (b->n + n + 1 > c) c *= 2;
        b->p = realloc(b->p, c);
        b->cap = c;
    }
    memcpy(b->p + b->n, s, n);
    b->n += n;
    b->p[b->n] = 0;
}
static void sb_s(sbuf *b, const char *s) { sb_put(b, s, strlen(s)); }
static void sb_f(sbuf *b, const char *fmt, ...) __printflike(2, 3);
static void sb_f(sbuf *b, const char *fmt, ...) {
    char tmp[256];
    va_list ap;
    va_start(ap, fmt);
    int n = vsnprintf(tmp, sizeof tmp, fmt, ap);
    va_end(ap);
    if (n > 0) sb_put(b, tmp, (size_t)n < sizeof tmp ? (size_t)n : sizeof tmp - 1);
}
static void sb_str(sbuf *b, const char *s) {
    sb_s(b, "\"");
    for (const unsigned char *c = (const unsigned char *)s; *c; c++) {
        switch (*c) {
            case '"': sb_s(b, "\\\""); break;
            case '\\': sb_s(b, "\\\\"); break;
            case '\n': sb_s(b, "\\n"); break;
            case '\r': sb_s(b, "\\r"); break;
            case '\t': sb_s(b, "\\t"); break;
            default:
                if (*c < 0x20) sb_f(b, "\\u%04x", *c);
                else sb_put(b, (const char *)c, 1);
        }
    }
    sb_s(b, "\"");
}
static void sb_nsstr(sbuf *b, NSString *s) {
    const char *u = s ? [s UTF8String] : NULL;
    sb_str(b, u ? u : "");
}
/* Integral values print without a fraction; JSON numbers either way. */
static void sb_num(sbuf *b, double v) {
    if (v != v) v = 0;
    if (v == (double)(long long)v) sb_f(b, "%lld", (long long)v);
    else sb_f(b, "%.2f", v);
}

/* ------------------------------------------------------------------ JSON request parsing
 * Requests are flat objects: {"id":1,"cmd":"press","path":"0/3","label":"Add note"}.
 * Values may be strings, numbers, true/false/null. Nested values are skipped. */

typedef struct { char key[32]; char *val; int is_str; } kv;
typedef struct { kv items[16]; int n; } req_t;

static const char *skip_ws(const char *p) { while (*p == ' ' || *p == '\t' || *p == '\r' || *p == '\n') p++; return p; }

static const char *parse_str(const char *p, sbuf *out) {
    if (*p != '"') return NULL;
    p++;
    while (*p && *p != '"') {
        if (*p == '\\') {
            p++;
            switch (*p) {
                case 'n': sb_s(out, "\n"); break;
                case 't': sb_s(out, "\t"); break;
                case 'r': sb_s(out, "\r"); break;
                case 'b': sb_s(out, "\b"); break;
                case 'f': sb_s(out, "\f"); break;
                case 'u': {
                    unsigned cp = 0;
                    for (int i = 1; i <= 4; i++) {
                        char h = p[i]; cp <<= 4;
                        if (h >= '0' && h <= '9') cp |= h - '0';
                        else if (h >= 'a' && h <= 'f') cp |= h - 'a' + 10;
                        else if (h >= 'A' && h <= 'F') cp |= h - 'A' + 10;
                        else return NULL;
                    }
                    p += 4;
                    if (cp >= 0xD800 && cp <= 0xDBFF && p[1] == '\\' && p[2] == 'u') {
                        unsigned lo = 0;
                        for (int i = 3; i <= 6; i++) {
                            char h = p[i]; lo <<= 4;
                            if (h >= '0' && h <= '9') lo |= h - '0';
                            else if (h >= 'a' && h <= 'f') lo |= h - 'a' + 10;
                            else if (h >= 'A' && h <= 'F') lo |= h - 'A' + 10;
                        }
                        if (lo >= 0xDC00 && lo <= 0xDFFF) { cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00); p += 6; }
                    }
                    char e[4]; int n = 0;
                    if (cp < 0x80) e[n++] = (char)cp;
                    else if (cp < 0x800) { e[n++] = (char)(0xC0 | (cp >> 6)); e[n++] = (char)(0x80 | (cp & 0x3F)); }
                    else if (cp < 0x10000) { e[n++] = (char)(0xE0 | (cp >> 12)); e[n++] = (char)(0x80 | ((cp >> 6) & 0x3F)); e[n++] = (char)(0x80 | (cp & 0x3F)); }
                    else { e[n++] = (char)(0xF0 | (cp >> 18)); e[n++] = (char)(0x80 | ((cp >> 12) & 0x3F)); e[n++] = (char)(0x80 | ((cp >> 6) & 0x3F)); e[n++] = (char)(0x80 | (cp & 0x3F)); }
                    sb_put(out, e, n);
                    break;
                }
                case 0: return NULL;
                default: sb_put(out, p, 1);
            }
            p++;
        } else {
            sb_put(out, p, 1);
            p++;
        }
    }
    if (*p != '"') return NULL;
    if (!out->p) sb_s(out, "");
    return p + 1;
}

static const char *skip_value(const char *p) {
    int depth = 0;
    do {
        p = skip_ws(p);
        if (*p == '"') { sbuf t = {0}; p = parse_str(p, &t); free(t.p); if (!p) return NULL; continue; }
        if (*p == '{' || *p == '[') depth++;
        else if (*p == '}' || *p == ']') depth--;
        else if (!*p) return NULL;
        p++;
    } while (depth > 0);
    return p;
}

static void req_free(req_t *r) { for (int i = 0; i < r->n; i++) free(r->items[i].val); r->n = 0; }

static int req_parse(const char *p, req_t *r) {
    r->n = 0;
    p = skip_ws(p);
    if (*p != '{') return -1;
    p = skip_ws(p + 1);
    if (*p == '}') return 0;
    for (;;) {
        sbuf k = {0};
        p = parse_str(skip_ws(p), &k);
        if (!p) { free(k.p); return -1; }
        p = skip_ws(p);
        if (*p != ':') { free(k.p); return -1; }
        p = skip_ws(p + 1);
        kv item = {{0}, NULL, 0};
        strncpy(item.key, k.p ? k.p : "", sizeof item.key - 1);
        free(k.p);
        if (*p == '"') {
            sbuf v = {0};
            p = parse_str(p, &v);
            if (!p) { free(v.p); return -1; }
            item.val = v.p ? v.p : strdup("");
            item.is_str = 1;
        } else if (*p == '{' || *p == '[') {
            p = skip_value(p);
            if (!p) return -1;
        } else {
            const char *s = p;
            while (*p && *p != ',' && *p != '}' && *p != ' ' && *p != '\n') p++;
            item.val = strndup(s, (size_t)(p - s));
        }
        if (item.val && r->n < 16) r->items[r->n++] = item; else free(item.val);
        p = skip_ws(p);
        if (*p == ',') { p++; continue; }
        if (*p == '}') return 0;
        return -1;
    }
}

static const char *req_get(const req_t *r, const char *key) {
    for (int i = 0; i < r->n; i++) if (!strcmp(r->items[i].key, key)) return r->items[i].val;
    return NULL;
}

/* ------------------------------------------------------------------ AppKit walk (main thread) */

static Class C(const char *name) { return NSClassFromString([NSString stringWithUTF8String:name]); }
static BOOL isa_(id o, const char *cls) { Class c = C(cls); return c && [o isKindOfClass:c]; }

static NSString *nonEmpty(id s) {
    if (![s isKindOfClass:[NSString class]]) return nil;
    return [(NSString *)s length] ? s : nil;
}

static id app_instance(void) {
    void *sym = dlsym(MBI_RTLD_DEFAULT, "NSApp");
    if (!sym) return nil;
    return *(__unsafe_unretained id *)sym;
}

static double g_screen_h; /* height of the primary screen, for the y flip */

static double primary_screen_height(void) {
    Class S = C("NSScreen");
    if (!S) return 0;
    NSArray *screens = [S screens];
    NSScreen *s = screens.count ? screens[0] : [S mainScreen];
    return s ? s.frame.size.height : 0;
}

/* Cocoa screen rect (bottom-left origin) -> X11 root rect (top-left origin). */
static NSRect to_x11(NSRect r) {
    r.origin.y = g_screen_h - (r.origin.y + r.size.height);
    return r;
}

static NSRect view_screen_rect(NSView *v) {
    NSWindow *w = v.window;
    NSRect inWin = [v convertRect:v.bounds toView:nil];
    NSRect wf = w ? w.frame : NSZeroRect;
    inWin.origin.x += wf.origin.x;
    inWin.origin.y += wf.origin.y;
    return to_x11(inWin);
}

static const char *role_of_view(NSView *v) {
    /* Most specific first. */
    if (isa_(v, "NSSecureTextField")) return "SecureTextField";
    if (isa_(v, "NSComboBox")) return "ComboBox";
    if (isa_(v, "NSSearchField")) return "SearchField";
    if (isa_(v, "NSTextField")) return [(NSTextField *)v isEditable] ? "TextField" : "StaticText";
    if (isa_(v, "NSPopUpButton")) return "PopUpButton";
    if (isa_(v, "NSButton")) return "Button";
    if (isa_(v, "NSSlider")) return "Slider";
    if (isa_(v, "NSStepper")) return "Stepper";
    if (isa_(v, "NSSegmentedControl")) return "SegmentedControl";
    if (isa_(v, "NSImageView")) return "Image";
    if (isa_(v, "NSProgressIndicator")) return "ProgressIndicator";
    if (isa_(v, "NSTextView")) return "TextArea";
    if (isa_(v, "NSTableView")) return "Table";
    if (isa_(v, "NSOutlineView")) return "Outline";
    if (isa_(v, "NSScrollView")) return "ScrollArea";
    if (isa_(v, "NSTabView")) return "TabGroup";
    if (isa_(v, "NSBox")) return "Group";
    return NULL;
}

static id safe_msg(id o, SEL s) {
    if (!o || ![o respondsToSelector:s]) return nil;
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Warc-performSelector-leaks"
    @try { return [o performSelector:s]; } @catch (id e) { return nil; }
#pragma clang diagnostic pop
}

typedef struct {
    sbuf *out;
    int count;
} walk_ctx;

static void emit_frame(sbuf *b, NSRect r) {
    sb_s(b, "\"frame\":{\"x\":"); sb_num(b, r.origin.x);
    sb_s(b, ",\"y\":"); sb_num(b, r.origin.y);
    sb_s(b, ",\"width\":"); sb_num(b, r.size.width);
    sb_s(b, ",\"height\":"); sb_num(b, r.size.height);
    sb_s(b, "}");
}

static void emit_opt(sbuf *b, const char *key, NSString *v) {
    if (!v) return;
    sb_s(b, ",\""); sb_s(b, key); sb_s(b, "\":"); sb_nsstr(b, v);
}

static void walk_view(walk_ctx *cx, NSView *v, NSString *path, int depth, BOOL winVisible) {
    sbuf *b = cx->out;
    cx->count++;
    const char *role = role_of_view(v);
    NSString *cls = NSStringFromClass([v class]);
    NSString *label = nil, *value = nil, *ident = nil;
    BOOL enabled = YES;

    if (isa_(v, "NSTextField")) {
        NSTextField *t = (NSTextField *)v;
        NSString *sv = nonEmpty(t.stringValue);
        if ([t isEditable]) {
            label = nonEmpty(safe_msg(t, @selector(placeholderString)));
            value = isa_(v, "NSSecureTextField") ? (sv ? @"•••" : nil) : (t.stringValue ?: @"");
        } else {
            label = sv;
            value = sv;
        }
    } else if (isa_(v, "NSButton")) {
        NSButton *bt = (NSButton *)v;
        label = nonEmpty(bt.title);
        @try { value = [NSString stringWithFormat:@"%ld", (long)bt.state]; } @catch (id e) {}
    } else if (isa_(v, "NSControl")) {
        @try { value = nonEmpty([(NSControl *)v stringValue]); } @catch (id e) {}
    }
    if (isa_(v, "NSControl")) {
        @try { enabled = [(NSControl *)v isEnabled]; } @catch (id e) {}
    }
    /* App-provided accessibility wins when present (Darling's AppKit has none built in). */
    NSString *axl = nonEmpty(safe_msg(v, @selector(accessibilityLabel)));
    if (axl) label = axl;
    if (!label) label = nonEmpty(safe_msg(v, @selector(accessibilityTitle)));
    if (!label) label = nonEmpty(v.toolTip);
    ident = nonEmpty(safe_msg(v, @selector(accessibilityIdentifier)));
    if (!ident) ident = nonEmpty(safe_msg(v, @selector(identifier)));
    /* Cocotron auto-assigns no identifiers; ignore AppKit's "_NS:123" style ones anyway. */
    if (ident && [ident hasPrefix:@"_NS:"]) ident = nil;

    NSRect fr = view_screen_rect(v);
    BOOL hidden = NO;
    @try { hidden = [v respondsToSelector:@selector(isHiddenOrHasHiddenAncestor)] ? [v isHiddenOrHasHiddenAncestor] : v.hidden; } @catch (id e) {}
    BOOL visible = winVisible && !hidden && fr.size.width > 0 && fr.size.height > 0;

    sb_s(b, "{\"role\":"); sb_str(b, role ? role : [cls UTF8String]);
    emit_opt(b, "label", label);
    emit_opt(b, "identifier", ident);
    emit_opt(b, "value", value);
    sb_s(b, ","); emit_frame(b, fr);
    sb_f(b, ",\"enabled\":%s,\"visible\":%s", enabled ? "true" : "false", visible ? "true" : "false");
    sb_s(b, ",\"class\":"); sb_nsstr(b, cls);
    sb_s(b, ",\"path\":"); sb_nsstr(b, path);

    NSArray *subs = depth < MBI_MAX_DEPTH ? v.subviews : nil;
    if (subs.count) {
        sb_s(b, ",\"children\":[");
        NSUInteger i = 0;
        for (NSView *c in subs) {
            if (i) sb_s(b, ",");
            walk_view(cx, c, [NSString stringWithFormat:@"%@/%lu", path, (unsigned long)i], depth + 1, winVisible);
            i++;
        }
        sb_s(b, "]");
    }
    sb_s(b, "}");
}

static NSArray *app_windows(id app) {
    NSArray *ws = nil;
    @try { ws = [app windows]; } @catch (id e) {}
    return ws ?: @[];
}

static void emit_tree(sbuf *b, int *countOut) {
    id app = app_instance();
    g_screen_h = primary_screen_height();
    NSString *name = [[NSProcessInfo processInfo] processName];
    walk_ctx cx = { b, 1 };
    NSRect screen = NSZeroRect;
    Class S = C("NSScreen");
    if (S && app) {
        NSArray *screens = [S screens];
        if (screens.count) screen = ((NSScreen *)screens[0]).frame;
    }
    /* The root's frame is the primary screen (X11 root window) once AppKit is up. */
    sb_s(b, "{\"role\":\"Application\"");
    emit_opt(b, "label", nonEmpty(name));
    sb_s(b, ","); emit_frame(b, screen);
    sb_f(b, ",\"enabled\":true,\"visible\":%s,\"path\":\"\",\"pid\":%d", app ? "true" : "false", (int)getpid());
    if (app) {
        NSArray *ws = app_windows(app);
        if (ws.count) {
            sb_s(b, ",\"children\":[");
            NSUInteger wi = 0;
            for (NSWindow *w in ws) {
                if (wi) sb_s(b, ",");
                NSString *wpath = [NSString stringWithFormat:@"%lu", (unsigned long)wi];
                BOOL wvis = NO;
                @try { wvis = w.isVisible; } @catch (id e) {}
                cx.count++;
                sb_s(b, "{\"role\":\"Window\"");
                emit_opt(b, "label", nonEmpty(w.title));
                emit_opt(b, "identifier", nonEmpty(safe_msg(w, @selector(identifier))));
                sb_s(b, ","); emit_frame(b, to_x11(w.frame));
                sb_f(b, ",\"enabled\":true,\"visible\":%s", wvis ? "true" : "false");
                sb_s(b, ",\"class\":"); sb_nsstr(b, NSStringFromClass([w class]));
                sb_s(b, ",\"path\":"); sb_nsstr(b, wpath);
                @try { sb_f(b, ",\"window_number\":%ld,\"key\":%s", (long)w.windowNumber, w.isKeyWindow ? "true" : "false"); } @catch (id e) {}
                NSView *cv = w.contentView;
                if (cv) {
                    sb_s(b, ",\"children\":[");
                    walk_view(&cx, cv, [wpath stringByAppendingString:@"/0"], 0, wvis);
                    sb_s(b, "]");
                }
                sb_s(b, "}");
                wi++;
            }
            sb_s(b, "]");
        }
    }
    sb_s(b, "}");
    if (countOut) *countOut = cx.count;
}

/* Resolve a target: "path" ("<window>/0/<subview>/..."), else first DFS match on
 * identifier, else on label (+ optional role), else on value. */
static NSView *view_at_path(id app, NSString *path) {
    NSArray *parts = [path componentsSeparatedByString:@"/"];
    if (parts.count < 2) return nil;
    NSArray *ws = app_windows(app);
    NSInteger wi = [parts[0] integerValue];
    if (wi < 0 || (NSUInteger)wi >= ws.count || [parts[1] integerValue] != 0) return nil;
    NSView *v = ((NSWindow *)ws[wi]).contentView;
    for (NSUInteger i = 2; v && i < parts.count; i++) {
        NSArray *subs = v.subviews;
        NSInteger k = [parts[i] integerValue];
        v = (k >= 0 && (NSUInteger)k < subs.count) ? subs[k] : nil;
    }
    return v;
}

static BOOL view_matches(NSView *v, NSString *key, NSString *want, const char *role) {
    if (role) {
        const char *r = role_of_view(v);
        NSString *rs = r ? [NSString stringWithUTF8String:r] : NSStringFromClass([v class]);
        if (![rs isEqualToString:[NSString stringWithUTF8String:role]]) return NO;
    }
    if ([key isEqualToString:@"identifier"]) {
        NSString *a = nonEmpty(safe_msg(v, @selector(accessibilityIdentifier)));
        NSString *i = nonEmpty(safe_msg(v, @selector(identifier)));
        return [a isEqualToString:want] || [i isEqualToString:want];
    }
    if ([key isEqualToString:@"label"]) {
        NSString *ax = nonEmpty(safe_msg(v, @selector(accessibilityLabel)));
        if ([ax isEqualToString:want]) return YES;
        if (isa_(v, "NSButton")) return [[(NSButton *)v title] isEqualToString:want];
        if (isa_(v, "NSTextField")) {
            NSTextField *t = (NSTextField *)v;
            if ([t isEditable]) return [nonEmpty(safe_msg(t, @selector(placeholderString))) isEqualToString:want];
            return [t.stringValue isEqualToString:want];
        }
        return [v.toolTip isEqualToString:want];
    }
    if ([key isEqualToString:@"value"] && isa_(v, "NSControl")) {
        return [[(NSControl *)v stringValue] isEqualToString:want];
    }
    return NO;
}

static NSView *find_view(NSView *v, NSString *key, NSString *want, const char *role, int depth) {
    if (view_matches(v, key, want, role)) return v;
    if (depth > MBI_MAX_DEPTH) return nil;
    for (NSView *c in v.subviews) {
        NSView *hit = find_view(c, key, want, role, depth + 1);
        if (hit) return hit;
    }
    return nil;
}

static NSView *resolve_target(const req_t *r, NSString **err) {
    id app = app_instance();
    if (!app) { *err = @"no NSApp yet"; return nil; }
    const char *path = req_get(r, "path");
    if (path) {
        NSView *v = view_at_path(app, [NSString stringWithUTF8String:path]);
        if (!v) *err = [NSString stringWithFormat:@"no element at path %s", path];
        return v;
    }
    const char *role = req_get(r, "role");
    for (NSString *key in @[@"identifier", @"label", @"value"]) {
        const char *want = req_get(r, [key UTF8String]);
        if (!want) continue;
        NSString *w = [NSString stringWithUTF8String:want];
        for (NSWindow *win in app_windows(app)) {
            NSView *cv = win.contentView;
            NSView *hit = cv ? find_view(cv, key, w, role, 0) : nil;
            if (hit) return hit;
        }
        *err = [NSString stringWithFormat:@"no element with %@ == \"%s\"%s%s", key, want, role ? " and role " : "", role ? role : ""];
        return nil;
    }
    *err = @"request needs one of: path, identifier, label, value";
    return nil;
}

/* ------------------------------------------------------------------ request handling */

@interface MBIJob : NSObject {
@public
    req_t *req;
    sbuf out;           /* the response body (without id/ok) built on the main thread */
    int ok;
    volatile int done;
    pthread_mutex_t mu;
}
- (void)run;
@end

static void elem_brief(sbuf *b, NSView *v) {
    const char *role = role_of_view(v);
    sb_s(b, ",\"element\":{\"role\":"); sb_str(b, role ? role : [NSStringFromClass([v class]) UTF8String]);
    sb_s(b, ","); emit_frame(b, view_screen_rect(v));
    sb_s(b, "}");
}

@implementation MBIJob
/* The job owns its request and output buffer; ARC keeps it alive while a queued
 * main-thread perform still references it, even after the socket thread gave up. */
- (void)dealloc {
    if (req) { req_free(req); free(req); }
    free(out.p);
    pthread_mutex_destroy(&mu);
}
- (void)run {
    @autoreleasepool {
        const char *cmd = req_get(req, "cmd");
        if (!cmd) cmd = "";
        NSString *err = nil;
        @try {
            if (!strcmp(cmd, "tree")) {
                int count = 0;
                sb_s(&out, ",\"tree\":");
                emit_tree(&out, &count);
                sb_f(&out, ",\"count\":%d", count);
                ok = 1;
            } else if (!strcmp(cmd, "press") || !strcmp(cmd, "set_value") || !strcmp(cmd, "focus")) {
                g_screen_h = primary_screen_height();
                NSView *v = resolve_target(req, &err);
                if (v) {
                    if (!strcmp(cmd, "press")) {
                        if (!isa_(v, "NSControl")) err = [NSString stringWithFormat:@"%@ is not an NSControl; cannot press", NSStringFromClass([v class])];
                        else if (![(NSControl *)v isEnabled]) err = @"element is disabled";
                        else { [(NSControl *)v performClick:nil]; ok = 1; }
                    } else if (!strcmp(cmd, "set_value")) {
                        const char *val = req_get(req, "value_to_set");
                        if (!val) val = req_get(req, "text");
                        if (!val) err = @"set_value needs \"text\"";
                        else if (!isa_(v, "NSControl")) err = [NSString stringWithFormat:@"%@ is not an NSControl; cannot set value", NSStringFromClass([v class])];
                        else {
                            NSControl *c = (NSControl *)v;
                            [c setStringValue:[NSString stringWithUTF8String:val]];
                            const char *commit = req_get(req, "commit");
                            if (commit && !strcmp(commit, "true") && c.action) [c sendAction:c.action to:c.target];
                            ok = 1;
                        }
                    } else {
                        NSWindow *w = v.window;
                        if (!w) err = @"element has no window";
                        else {
                            [w makeKeyAndOrderFront:nil];
                            ok = [w makeFirstResponder:v] ? 1 : 0;
                            if (!ok) err = @"makeFirstResponder: returned NO";
                        }
                    }
                    if (ok) elem_brief(&out, v);
                }
            } else {
                err = [NSString stringWithFormat:@"unknown cmd \"%s\" (ping, tree, press, set_value, focus)", cmd];
            }
        } @catch (id e) {
            err = [NSString stringWithFormat:@"exception: %@", e];
            ok = 0;
        }
        if (!ok && err) { sb_s(&out, ",\"error\":"); sb_nsstr(&out, err); }
        pthread_mutex_lock(&mu);
        done = 1;
        pthread_mutex_unlock(&mu);
    }
}
@end

static void handle_line(const char *line, sbuf *resp) {
    req_t *r = calloc(1, sizeof *r);
    if (req_parse(line, r) != 0) {
        req_free(r); free(r);
        sb_s(resp, "{\"ok\":false,\"error\":\"bad JSON request\"}\n");
        return;
    }
    const char *rid = req_get(r, "id");
    const char *cmd = req_get(r, "cmd");
    sb_s(resp, "{\"id\":");
    /* Echo id as given: strings stay strings, numbers stay numbers. */
    int idIsStr = 0;
    for (int i = 0; i < r->n; i++) if (!strcmp(r->items[i].key, "id")) idIsStr = r->items[i].is_str;
    if (!rid) sb_s(resp, "null");
    else if (idIsStr) sb_str(resp, rid);
    else sb_s(resp, rid);

    if (cmd && !strcmp(cmd, "ping")) {
        id app = app_instance();
        NSString *pn = [[NSProcessInfo processInfo] processName];
        sb_f(resp, ",\"ok\":true,\"version\":\"" MBI_VERSION "\",\"pid\":%d,\"app\":%s,\"process\":", (int)getpid(), app ? "true" : "false");
        sb_nsstr(resp, pn);
        sb_s(resp, "}\n");
        req_free(r); free(r);
        return;
    }

    MBIJob *job = [MBIJob new];
    pthread_mutex_init(&job->mu, NULL);
    job->req = r;
    double t0 = mono_now();
    [job performSelectorOnMainThread:@selector(run) withObject:nil waitUntilDone:NO
                               modes:@[@"kCFRunLoopCommonModes", @"kCFRunLoopDefaultMode", @"NSModalPanelRunLoopMode", @"NSEventTrackingRunLoopMode"]];
    int finished = 0;
    for (;;) {
        pthread_mutex_lock(&job->mu);
        finished = job->done;
        pthread_mutex_unlock(&job->mu);
        if (finished) break;
        if (mono_now() - t0 > g_main_timeout) break;
        usleep(2000);
    }
    double ms = (mono_now() - t0) * 1000.0;
    if (!finished) {
        sb_f(resp, ",\"ok\":false,\"error\":\"main thread did not answer within %.1f s (is the app's run loop running?)\"}\n", g_main_timeout);
        return;
    }
    sb_f(resp, ",\"ok\":%s,\"ms\":%.1f", job->ok ? "true" : "false", ms);
    if (job->out.p) sb_put(resp, job->out.p, job->out.n);
    sb_s(resp, "}\n");
}

/* ------------------------------------------------------------------ server */

static int write_all(int fd, const char *p, size_t n) {
    while (n) {
        ssize_t w = write(fd, p, n);
        if (w < 0) { if (errno == EINTR) continue; return -1; }
        p += w; n -= (size_t)w;
    }
    return 0;
}

static void serve_conn(int fd) {
    int one = 1;
    setsockopt(fd, MBI_SOL_SOCKET, MBI_SO_NOSIGPIPE, &one, sizeof one);
    sbuf in = {0};
    char buf[8192];
    for (;;) {
        ssize_t n = read(fd, buf, sizeof buf);
        logf_("read fd %d -> %ld (errno %d)", fd, (long)n, n < 0 ? errno : 0);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) break;
        sb_put(&in, buf, (size_t)n);
        if (in.n > MBI_MAX_REQ) break;
        char *nl;
        while (in.p && (nl = memchr(in.p, '\n', in.n))) {
            *nl = 0;
            sbuf resp = {0};
            @autoreleasepool {
                if (nl != in.p) handle_line(in.p, &resp);
            }
            size_t used = (size_t)(nl - in.p) + 1;
            memmove(in.p, nl + 1, in.n - used);
            in.n -= used;
            in.p[in.n] = 0;
            if (resp.p && write_all(fd, resp.p, resp.n) < 0) { free(resp.p); goto out; }
            free(resp.p);
        }
    }
out:
    free(in.p);
    close(fd);
}

typedef struct { int fd; } listener;

static void *accept_loop(void *arg) {
    int lfd = (int)(long)arg;
    for (;;) {
        /* Darling's accept() emulation writes the peer address unconditionally, so passing
         * NULL crashes the process (observed in E2B); always give it a buffer. */
        char peer[256];
        mbi_socklen_t plen = sizeof peer;
#ifdef MBI_TEST_NULL_ACCEPT /* negative control for the note above */
        int fd = accept(lfd, NULL, NULL);
        (void)peer; (void)plen;
#else
        int fd = accept(lfd, (struct mbi_sockaddr *)peer, &plen);
#endif
        if (fd < 0) { if (errno == EINTR) continue; logf_("accept: errno %d", errno); usleep(100000); continue; }
        fcntl(fd, F_SETFD, FD_CLOEXEC);
        logf_("accepted fd %d on listener %d", fd, lfd);
        serve_conn(fd);
        logf_("closed fd %d", fd);
    }
    return NULL;
}

static int listen_unix(const char *path) {
    struct mbi_sockaddr_un sa;
    memset(&sa, 0, sizeof sa);
    if (strlen(path) >= sizeof sa.sun_path) { fprintf(stderr, "macbox-inspector: socket path too long (max 103 bytes): %s\n", path); return -1; }
    int fd = socket(MBI_AF_UNIX, MBI_SOCK_STREAM, 0);
    if (fd < 0) { fprintf(stderr, "macbox-inspector: socket: errno %d\n", errno); return -1; }
    sa.sun_family = MBI_AF_UNIX;
    strncpy(sa.sun_path, path, sizeof sa.sun_path - 1);
    sa.sun_len = (uint8_t)sizeof sa;
    unlink(path);
    if (bind(fd, (struct mbi_sockaddr *)&sa, sizeof sa) != 0) { fprintf(stderr, "macbox-inspector: bind %s: errno %d\n", path, errno); close(fd); return -1; }
    chmod(path, 0666);
    if (listen(fd, 8) != 0) { fprintf(stderr, "macbox-inspector: listen: errno %d\n", errno); close(fd); return -1; }
    return fd;
}

static int listen_tcp(int port) {
    int fd = socket(MBI_AF_INET, MBI_SOCK_STREAM, 0);
    if (fd < 0) return -1;
    int one = 1;
    setsockopt(fd, MBI_SOL_SOCKET, MBI_SO_REUSEADDR, &one, sizeof one);
    struct mbi_sockaddr_in sa;
    memset(&sa, 0, sizeof sa);
    sa.sin_len = sizeof sa;
    sa.sin_family = MBI_AF_INET;
    sa.sin_port = (uint16_t)(((port & 0xff) << 8) | ((port >> 8) & 0xff));
    sa.sin_addr = 0x0100007f; /* 127.0.0.1 in network byte order on little-endian x86_64 */
    if (bind(fd, (struct mbi_sockaddr *)&sa, sizeof sa) != 0) { fprintf(stderr, "macbox-inspector: bind tcp %d: errno %d\n", port, errno); close(fd); return -1; }
    if (listen(fd, 8) != 0) { close(fd); return -1; }
    return fd;
}

static void start_listener(int fd, const char *what) {
    pthread_t t;
    /* Not inherited across exec: a stale listener with no accept thread would make clients
     * connect and then hang. */
    fcntl(fd, F_SETFD, FD_CLOEXEC);
    if (pthread_create(&t, NULL, accept_loop, (void *)(long)fd) == 0) {
        pthread_detach(t);
        fprintf(stderr, "macbox-inspector: listening on %s (pid %d)\n", what, (int)getpid());
        fflush(stderr);
    }
}

/* Should this process serve? `darling shell` runs the app through Darling's /bin/sh (and
 * env given on the Linux side reaches every process it starts), so the dylib is also loaded
 * into shells and helpers. Only the target serves; everything else leaves the env alone so it
 * reaches the app. MACBOX_INSPECTOR_TARGET (basename or full path of the main executable)
 * picks the target explicitly; without it, any process that has AppKit loaded is the target. */
static int is_target(const char **mainOut) {
    const char *main = _dyld_get_image_name(0);
    if (!main) main = "";
    *mainOut = main;
    const char *want = getenv("MACBOX_INSPECTOR_TARGET");
    if (want && *want) {
        const char *base = strrchr(main, '/');
        base = base ? base + 1 : main;
        return !strcmp(base, want) || !strcmp(main, want);
    }
    return NSClassFromString(@"NSApplication") != nil;
}

__attribute__((constructor)) static void macbox_inspector_init(void) {
    const char *sock = getenv("MACBOX_INSPECTOR_SOCKET");
    const char *port = getenv("MACBOX_INSPECTOR_TCP_PORT");
    const char *v = getenv("MACBOX_INSPECTOR_VERBOSE");
    const char *to = getenv("MACBOX_INSPECTOR_TIMEOUT");
    g_verbose = v && *v && strcmp(v, "0");
    if (to && atof(to) > 0) g_main_timeout = atof(to);
    const char *main = NULL;
    if (!is_target(&main)) {
        logf_("not the target (%s); passing the environment on", main);
        return;
    }
    /* Children the app spawns must not inherit the injection: they would try to bind the
     * same socket. MACBOX_INSPECTOR_INHERIT=1 keeps the variables. */
    char sockCopy[1024] = {0};
    if (sock) strncpy(sockCopy, sock, sizeof sockCopy - 1);
    int p = port ? atoi(port) : 0;
    const char *keep = getenv("MACBOX_INSPECTOR_INHERIT");
    if (!(keep && !strcmp(keep, "1"))) {
        unsetenv("DYLD_INSERT_LIBRARIES");
        unsetenv("MACBOX_INSPECTOR_SOCKET");
        unsetenv("MACBOX_INSPECTOR_TCP_PORT");
    }
    if (!sockCopy[0] && p <= 0) {
        fprintf(stderr, "macbox-inspector: loaded into %s, but neither MACBOX_INSPECTOR_SOCKET nor MACBOX_INSPECTOR_TCP_PORT is set; not listening\n", main);
        return;
    }
    if (sockCopy[0]) {
        int fd = listen_unix(sockCopy);
        if (fd >= 0) start_listener(fd, sockCopy);
    }
    if (p > 0 && p < 65536) {
        int fd = listen_tcp(p);
        if (fd >= 0) {
            char what[64];
            snprintf(what, sizeof what, "tcp 127.0.0.1:%d", p);
            start_listener(fd, what);
        }
    }
}
