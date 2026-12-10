/* perf_longtext.m - regression test for the idle CPU spin of a focused NSTextField holding long
 * text (research/perf/BASELINE.md section 6: 500+ characters -> 93-96 % of a core).
 * SPDX-License-Identifier: MIT OR Apache-2.0
 *
 * The app focuses a text field, inserts $PERF_CHARS characters (default 4000) through the field
 * editor (-insertText:, what typing or pasting does), lets it settle for 2 s, then measures its own
 * CPU time (getrusage) over a 5 s idle window and prints
 *     PERF chars=<n> cpu_pct=<x> [PASS|FAIL]       (PASS when < 10 % of one core)
 * and exits 0/1. PERF_EXTERNAL=1: the text is typed from outside (linux/perf-e2e.sh uses
 * xdotool) - the app waits until the field holds $PERF_CHARS characters. With PERF_PROFILE=1 it also samples itself with SIGPROF (setitimer, 1 ms) during
 * the window and prints the 25 functions present in the most samples (inclusive, symbolised with
 * dladdr) - an in-process sampling profiler that works under Darling, where Linux perf cannot
 * symbolise Mach-O code (on Darling SIGPROF sampling hangs the app; use PERF_TRACE=1 there: it
 * prints the inclusive wall time of the AppKit text-system methods on the typing path). Same source on macOS (reference) and Darling.
 */
#import "fidelity_compat.h"
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/time.h>
#if __has_include(<dlfcn.h>) && __has_include(<sys/resource.h>)
#include <dlfcn.h>
#include <execinfo.h>
#include <sys/resource.h>
#else
/* macbox's clean-room SDK lacks these headers; Darwin ABI declarations (libSystem exports) */
typedef struct { const char *dli_fname; void *dli_fbase; const char *dli_sname; void *dli_saddr; } Dl_info;
int dladdr(const void *addr, Dl_info *info);
int backtrace(void **buf, int size);
struct rusage { struct timeval ru_utime, ru_stime; long ru_opaque[14]; };
#define RUSAGE_SELF 0
int getrusage(int who, struct rusage *u);
struct itimerval { struct timeval it_interval, it_value; };
#define ITIMER_PROF 2
int setitimer(int which, const struct itimerval *v, struct itimerval *old);
#endif
#ifndef SIGPROF
#define SIGPROF 27
#endif

@interface NSControl (PerfDecls)
- (id)currentEditor;
@end
@interface NSObject (PerfDecls)
- (void)insertText:(id)s;
@end

#define MAXS 20000
#define DEPTH 48
static void *g_stack[MAXS][DEPTH];
static int g_depth[MAXS];
static volatile int g_n, g_on;

static void prof(int sig) {
    if (!g_on || g_n >= MAXS) return;
    int i = g_n++;
    g_depth[i] = backtrace(g_stack[i], DEPTH);
}

static double cpuSeconds(void) {
    struct rusage u;
    getrusage(RUSAGE_SELF, &u);
    return u.ru_utime.tv_sec + u.ru_utime.tv_usec / 1e6 + u.ru_stime.tv_sec + u.ru_stime.tv_usec / 1e6;
}
static double wallSeconds(void) {
    struct timeval t;
    gettimeofday(&t, NULL);
    return t.tv_sec + t.tv_usec / 1e6;
}

static void report(void) {
    NSMutableDictionary *counts = [NSMutableDictionary dictionary];
    for (int i = 0; i < g_n; i++) {
        NSMutableDictionary *seen = [NSMutableDictionary dictionary];
        for (int d = 2; d < g_depth[i]; d++) {   /* skip the handler + trampoline */
            Dl_info info;
            NSString *name;
            memset(&info, 0, sizeof info);
            if (dladdr(g_stack[i][d], &info) && info.dli_sname) name = [NSString stringWithUTF8String:info.dli_sname];
            else name = [NSString stringWithFormat:@"%s+?", info.dli_fname && strrchr(info.dli_fname, '/') ? strrchr(info.dli_fname, '/') + 1 : "?"];
            if (seen[name]) continue;
            seen[name] = @1;
            counts[name] = @([counts[name] intValue] + 1);
        }
    }
    printf("PROFILE samples=%d (inclusive %% of samples)\n", g_n);
    for (int shown = 0; shown < 25; shown++) {
        NSString *best = nil;
        int bestN = 0;
        for (NSString *k in [counts allKeys])
            if ([counts[k] intValue] > bestN) { bestN = [counts[k] intValue]; best = k; }
        if (!best) break;
        printf("  %5.1f%%  %s\n", 100.0 * bestN / (g_n ? g_n : 1), [best UTF8String]);
        [counts removeObjectForKey:best];
    }
}

/* ---- PERF_TRACE=1: inclusive wall time of selected AppKit methods (method swizzling) ----
 * SIGPROF sampling hangs the app under Darling, so the attribution there uses this instead. */
#import <objc/runtime.h>
#define MAXT 64
typedef struct { SEL sel; Class cls; IMP imp; double total; long calls; int depth; char kind; } Trace;
static Trace g_tr[MAXT];
static int g_ntr;
static Trace *tr(SEL s) { for (int i = 0; i < g_ntr; i++) if (g_tr[i].sel == s) return &g_tr[i]; return NULL; }
#define TIMED(call) { Trace *t = tr(_cmd); double t0 = t->depth++ ? 0 : wallSeconds(); call; if (!--t->depth) t->total += wallSeconds() - t0; t->calls++; }
static void w_v(id self, SEL _cmd) { TIMED(((void (*)(id, SEL))tr(_cmd)->imp)(self, _cmd)) }
static void w_o(id self, SEL _cmd, id a) { TIMED(((void (*)(id, SEL, id))tr(_cmd)->imp)(self, _cmd, a)) }
static void w_r(id self, SEL _cmd, NSRect a) { TIMED(((void (*)(id, SEL, NSRect))tr(_cmd)->imp)(self, _cmd, a)) }
static void w_b(id self, SEL _cmd, BOOL a) { TIMED(((void (*)(id, SEL, BOOL))tr(_cmd)->imp)(self, _cmd, a)) }
static void w_rp(id self, SEL _cmd, NSRange a, NSPoint b) { TIMED(((void (*)(id, SEL, NSRange, NSPoint))tr(_cmd)->imp)(self, _cmd, a, b)) }
static void w_g(id self, SEL _cmd, NSRange a) { TIMED(((void (*)(id, SEL, NSRange))tr(_cmd)->imp)(self, _cmd, a)) }
static void w_rcb(id self, SEL _cmd, NSRect a, id b, BOOL c) { TIMED(((void (*)(id, SEL, NSRect, id, BOOL))tr(_cmd)->imp)(self, _cmd, a, b, c)) }
static void trace(const char *cls, const char *sel, char kind) {
    Class c = objc_getClass(cls);
    SEL s = sel_registerName(sel);
    Method m = c ? class_getInstanceMethod(c, s) : NULL;
    if (!m || g_ntr >= MAXT || tr(s)) return;
    IMP w = kind == 'v' ? (IMP)w_v : kind == 'o' ? (IMP)w_o : kind == 'r' ? (IMP)w_r : kind == 'b' ? (IMP)w_b
          : kind == 'p' ? (IMP)w_rp : kind == 'g' ? (IMP)w_g : (IMP)w_rcb;
    Trace *t = &g_tr[g_ntr++];
    t->sel = s; t->cls = c; t->kind = kind;
    t->imp = method_getImplementation(m);
    class_replaceMethod(c, s, w, method_getTypeEncoding(m));
}
static void installTrace(void) {
    trace("NSTextView", "keyDown:", 'o');
    trace("NSTextView", "insertText:", 'o');
    trace("NSTextView", "interpretKeyEvents:", 'o');
    trace("NSTextView", "drawRect:", 'r');
    trace("NSTextView", "sizeToFit", 'v');
    trace("NSTextView", "scrollRangeToVisible:", 'g');
    trace("NSTextView", "didChangeText", 'v');
    trace("NSTextView", "setSelectedRange:", 'g');
    trace("NSTextView", "updateInsertionPointStateAndRestartTimer:", 'b');
    trace("NSTextView", "drawInsertionPointInRect:color:turnedOn:", 'c');
    trace("NSTextView", "_insertionPointTimerFired:", 'o');
    trace("NSTextStorage", "processEditing", 'v');
    trace("NSLayoutManager", "drawGlyphsForGlyphRange:atPoint:", 'p');
    trace("NSLayoutManager", "drawBackgroundForGlyphRange:atPoint:", 'p');
    trace("NSLayoutManager", "validateGlyphsAndLayoutForContainer:", 'o');
    trace("NSControl", "textDidChange:", 'o');
    trace("NSTextField", "textDidChange:", 'o');
    trace("NSWindow", "displayIfNeeded", 'v');
    trace("NSWindow", "flushWindow", 'v');
    trace("NSWindow", "sendEvent:", 'o');
    trace("NSView", "displayIfNeeded", 'v');
    trace("NSClipView", "scrollToPoint:", 'v');
}
static void reportTrace(double wall) {
    printf("TRACE inclusive wall time over %.2f s (method: total_s calls ms/call)\n", wall);
    for (int k = 0; k < g_ntr; k++) {
        int b = -1;
        for (int i = 0; i < g_ntr; i++) if (g_tr[i].calls >= 0 && (b < 0 || g_tr[i].total > g_tr[b].total)) b = i;
        if (b < 0) break;
        if (g_tr[b].calls)
            printf("  %-55s %7.2f %6ld %7.2f\n", sel_getName(g_tr[b].sel), g_tr[b].total, g_tr[b].calls, 1000 * g_tr[b].total / g_tr[b].calls);
        g_tr[b].calls = -1;
    }
}

@interface Perf : NSObject
@property (strong) NSWindow *w;
@property (strong) NSTextField *field;
@property double cpu0, wall0;
@end
@implementation Perf
- (void)fill:(id)x {
    [self.w makeFirstResponder:self.field];
    int n = getenv("PERF_CHARS") ? atoi(getenv("PERF_CHARS")) : 4000;
    NSMutableString *s = [NSMutableString string];
    for (int i = 0; i < n; i++) [s appendFormat:@"%c", 'a' + (i * 7) % 26];
    id ed = [self.field currentEditor];
    if (getenv("PERF_EXTERNAL")) {            /* text arrives as real key events (xdotool) */
        printf("ready-for-typing\n"); fflush(stdout);
        if (getenv("PERF_PROFILE")) {          /* profile the typing itself */
            signal(SIGPROF, prof);
            struct itimerval it = {{0, 1000}, {0, 1000}};
            setitimer(ITIMER_PROF, &it, NULL);
            g_on = 1;
        }
        self.cpu0 = cpuSeconds();
        self.wall0 = wallSeconds();
        [self performSelector:@selector(waitTyped:) withObject:@(n) afterDelay:0.5];
        return;
    }
    if (n) [ed insertText:s];
    printf("filled chars=%lu editing=%d\n", (unsigned long)[[ed string] length], ed != nil);
    fflush(stdout);
    [self performSelector:@selector(start:) withObject:nil afterDelay:2.0];
}
- (void)waitTyped:(NSNumber *)n {
    NSUInteger have = [[[self.field currentEditor] string] length];
    static NSUInteger last; static int stable;
    stable = (have == last) ? stable + 1 : 0;
    last = have;
    if (have >= [n unsignedIntegerValue] || (have > 0 && stable >= 20)) {
        g_on = 0;
        printf("filled chars=%lu (typed) at=%.3f typing_cpu_s=%.2f\n", (unsigned long)have, wallSeconds(), cpuSeconds() - self.cpu0);
        if (getenv("PERF_TRACE")) reportTrace(wallSeconds() - self.wall0);
        fflush(stdout);
        [self performSelector:@selector(start:) withObject:nil afterDelay:2.0];
    } else [self performSelector:@selector(waitTyped:) withObject:n afterDelay:0.1];
}
- (void)start:(id)x {
    self.cpu0 = cpuSeconds();
    self.wall0 = wallSeconds();
    if (getenv("PERF_PROFILE") && !getenv("PERF_EXTERNAL")) {
        signal(SIGPROF, prof);
        struct itimerval it = {{0, 1000}, {0, 1000}};
        setitimer(ITIMER_PROF, &it, NULL);
        g_on = 1;
    }
    [self performSelector:@selector(stop:) withObject:nil afterDelay:5.0];
}
- (void)stop:(id)x {
    g_on = 0;
    struct itimerval off = {{0, 0}, {0, 0}};
    setitimer(ITIMER_PROF, &off, NULL);
    double pct = 100.0 * (cpuSeconds() - self.cpu0) / (wallSeconds() - self.wall0);
    unsigned long n = (unsigned long)[[[self.field currentEditor] string] length];
    printf("PERF chars=%lu cpu_pct=%.1f %s\n", n, pct, pct < 10 ? "PASS" : "FAIL");
    if (getenv("PERF_PROFILE")) report();
    fflush(stdout);
    exit(pct < 10 ? 0 : 1);
}
@end

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        if (getenv("PERF_TRACE")) installTrace();
        Perf *p = [Perf new];
        p.w = [[NSWindow alloc] initWithContentRect:NSMakeRect(100, 100, 420, 80)
                                          styleMask:(NSWindowStyleMaskTitled | NSWindowStyleMaskClosable)
                                            backing:NSBackingStoreBuffered defer:NO];
        p.w.title = @"Long text";
        p.field = [[NSTextField alloc] initWithFrame:NSMakeRect(20, 28, 380, 24)];
        [[p.w contentView] addSubview:p.field];
        [p.w makeKeyAndOrderFront:nil];
        printf("window shown\n"); fflush(stdout);
        [p performSelector:@selector(fill:) withObject:nil afterDelay:0.5];
        [NSApp run];
    }
    return 0;
}
