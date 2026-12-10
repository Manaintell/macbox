/* macbox compat2 - library entry point and method-installation helpers.
 * SPDX-License-Identifier: MIT OR Apache-2.0
 * Written from scratch for macbox. Loaded with DYLD_INSERT_LIBRARIES (Darling's dyld honours
 * it) or linked into an app. Links Foundation and CFNetwork only; AppKit fixes are installed
 * when AppKit's classes appear (so a command-line tool never pulls in AppKit/X11). */
#import "MBXCommon.h"
#include <string.h>
#include <stdlib.h>
#include <stdio.h>

int mbx_verbose;

BOOL mbx_disabled(const char *feature) {
    const char *d = getenv("MACBOX_COMPAT2_DISABLE");
    if (!d || !*d) return NO;
    if (!strcmp(d, "all")) return YES;
    size_t n = strlen(feature);
    for (const char *p = d; (p = strstr(p, feature)); p += n) {
        BOOL startOK = (p == d || p[-1] == ',');
        BOOL endOK = (p[n] == 0 || p[n] == ',');
        if (startOK && endOK) return YES;
    }
    return NO;
}

IMP mbx_replace(Class cls, BOOL meta, SEL sel, IMP imp, const char *types) {
    if (!cls) return NULL;
    Class target = meta ? object_getClass((id)cls) : cls;
    Method m = class_getInstanceMethod(target, sel);
    IMP old = m ? method_getImplementation(m) : NULL;
    if (!types && m) types = method_getTypeEncoding(m);
    class_replaceMethod(target, sel, imp, types);
    MBX_LOG("%c[%s %s]%s", meta ? '+' : '-', class_getName(cls), sel_getName(sel), old ? " (replaced)" : "");
    return old;
}

BOOL mbx_add(Class cls, BOOL meta, SEL sel, IMP imp, const char *types) {
    if (!cls) return NO;
    Class target = meta ? object_getClass((id)cls) : cls;
    if (class_respondsToSelector(target, sel)) return NO;
    class_addMethod(target, sel, imp, types);
    MBX_LOG("%c[%s %s] (added)", meta ? '+' : '-', class_getName(cls), sel_getName(sel));
    return YES;
}

static void mbx_try_appkit(void) {
    static int done;
    if (done || !objc_getClass("NSApplication") || !objc_getClass("NSTableView")) return;
    done = 1;
    if (!mbx_disabled("table")) mbx_install_tableview();
    if (!mbx_disabled("document")) mbx_install_document();
}

static void mbx_on_add_image(const struct mach_header *mh, intptr_t slide) {
    (void)mh; (void)slide;
    mbx_try_appkit();
}

__attribute__((constructor)) static void mbx_compat2_init(void) {
    mbx_verbose = getenv("MACBOX_COMPAT2_VERBOSE") != NULL;
    if (mbx_disabled("all")) return;
    @autoreleasepool {
        if (!mbx_disabled("urlsession")) mbx_install_urlsession();
        if (!mbx_disabled("components")) mbx_install_components();
        if (!mbx_disabled("foundation")) mbx_install_foundation_fixes();
    }
    _dyld_register_func_for_add_image(mbx_on_add_image); /* also runs for images already loaded */
    MBX_LOG("loaded");
}
