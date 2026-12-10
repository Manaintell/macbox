// MacboxCompat.m - adds a few macOS 10.10-10.13 convenience methods that Darling's
// Cocotron-based AppKit/Foundation (release v0.1.20260608) lacks, so ordinary apps stop dying
// with "unrecognized selector". Written by macbox from the public API documentation; no Apple or
// third-party source. Each method is added with class_addMethod only when the class does not
// already respond to the selector, so a future Darling that implements it wins.
// Load with DYLD_INSERT_LIBRARIES=<darling path>/libMacboxCompat.dylib.
// It links only Foundation and libobjc: AppKit classes are looked up by name each time an image is
// added (_dyld_register_func_for_add_image), so a command-line tool never pulls in AppKit (doing so
// starts Darling's EGL/X11 stack and made a plain Foundation CLI hang).
//
// Selectors covered (all were found missing by research/real-apps/e2b/check-selectors.py):
//   +[NSButton buttonWithTitle:target:action:]           +[NSTextField labelWithString:]
//   +[NSTextField textFieldWithString:]                   +[NSTextField wrappingLabelWithString:]
//   +[NSSlider sliderWithValue:minValue:maxValue:target:action:]
//   -[NSGraphicsContext CGContext]                        (-> graphicsPort)
//   -[NSTableView makeViewWithIdentifier:owner:]          (-> nil: the delegate builds a new view)
//   -[NSTableColumn title], -[NSTableColumn setTitle:]    (-> headerCell string value)
//   +[NSFont systemFontOfSize:weight:]                    (-> systemFontOfSize:, weight ignored)
//   +[NSColor systemBlueColor] and friends                (-> blueColor, ...)
//   +[NSURLSessionConfiguration ephemeralSessionConfiguration] (-> defaultSessionConfiguration)
//   -[NSURLSession finishTasksAndInvalidate]              (-> no-op)
//   +[NSKeyedUnarchiver unarchivedObjectOfClasses:fromData:error:] (-> unarchiveObjectWithData:)
//   -[NSDictionary writeToURL:error:], -[NSArray writeToURL:error:] (-> writeToURL:atomically:)
#import <Cocoa/Cocoa.h>   // declarations only; AppKit is not linked
#import <mach-o/dyld.h>
#import <objc/message.h>
#import <objc/runtime.h>

static void addClassMethod(Class c, SEL s, IMP imp, const char *types) {
    if (!c || class_respondsToSelector(object_getClass(c), s)) return;
    class_addMethod(object_getClass(c), s, imp, types);
    if (getenv("MACBOX_COMPAT_VERBOSE")) fprintf(stderr, "macbox compat: +[%s %s]\n", class_getName(c), sel_getName(s));
}
static void addInstanceMethod(Class c, SEL s, IMP imp, const char *types) {
    if (!c || class_respondsToSelector(c, s)) return;
    class_addMethod(c, s, imp, types);
    if (getenv("MACBOX_COMPAT_VERBOSE")) fprintf(stderr, "macbox compat: -[%s %s]\n", class_getName(c), sel_getName(s));
}

static id buttonWithTitle(Class self, SEL _cmd, NSString *title, id target, SEL action) {
    NSButton *b = [[self alloc] initWithFrame:NSMakeRect(0, 0, 90, 28)];
    [b setTitle:title];
    [b setBezelStyle:NSBezelStyleRounded];
    [b setTarget:target];
    [b setAction:action];
    return b;
}
static id labelWithString(Class self, SEL _cmd, NSString *s) {
    NSTextField *t = [[self alloc] initWithFrame:NSMakeRect(0, 0, 200, 20)];
    [t setStringValue:s ?: @""];
    [t setEditable:NO];
    [t setSelectable:NO];
    [t setBezeled:NO];
    [t setDrawsBackground:NO];
    return t;
}
static id textFieldWithString(Class self, SEL _cmd, NSString *s) {
    NSTextField *t = [[self alloc] initWithFrame:NSMakeRect(0, 0, 200, 22)];
    [t setStringValue:s ?: @""];
    [t setEditable:YES];
    [t setBezeled:YES];
    return t;
}
static id sliderWithValue(Class self, SEL _cmd, double v, double lo, double hi, id target, SEL action) {
    NSSlider *s = [[self alloc] initWithFrame:NSMakeRect(0, 0, 200, 22)];
    [s setMinValue:lo];
    [s setMaxValue:hi];
    [s setDoubleValue:v];
    [s setTarget:target];
    [s setAction:action];
    return s;
}
static void *graphicsCGContext(id self, SEL _cmd) {
    void *(*port)(id, SEL) = (void *(*)(id, SEL))objc_msgSend;
    return port(self, @selector(graphicsPort));
}
static id makeViewNil(id self, SEL _cmd, NSString *ident, id owner) { return nil; }
static id systemFontWeight(Class self, SEL _cmd, CGFloat size, CGFloat weight) {
    return [self systemFontOfSize:size];
}
static id colorFallback(Class self, SEL _cmd) {
    const char *n = sel_getName(_cmd);
    if (strstr(n, "Blue")) return [self blueColor];
    if (strstr(n, "Red")) return [self redColor];
    if (strstr(n, "Green")) return [self greenColor];
    if (strstr(n, "Orange")) return [self orangeColor];
    if (strstr(n, "Gray") || strstr(n, "secondaryLabel")) return [self grayColor];
    if (strstr(n, "windowBackground")) return [self controlColor];
    return [self blackColor];  // labelColor, textColor-like
}
static void columnSetTitle(id self, SEL _cmd, NSString *t) { [[self headerCell] setStringValue:t ?: @""]; }
static id columnTitle(id self, SEL _cmd) { return [[self headerCell] stringValue]; }
static id ephemeralConfig(Class self, SEL _cmd) { return [self defaultSessionConfiguration]; }
static void finishTasks(id self, SEL _cmd) {}
static id unarchivedOfClasses(Class self, SEL _cmd, NSSet *classes, NSData *data, NSError **err) {
    if (err) *err = nil;
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    return [self unarchiveObjectWithData:data];
#pragma clang diagnostic pop
}
static BOOL writeToURLError(id self, SEL _cmd, NSURL *url, NSError **err) {
    BOOL ok = [self writeToURL:url atomically:YES];
    if (!ok && err) *err = [NSError errorWithDomain:NSCocoaErrorDomain code:NSFileWriteUnknownError userInfo:nil];
    return ok;
}

static void installAppKit(void);
static void installFoundation(void);
static void onAddImage(const struct mach_header *mh, intptr_t slide) { installAppKit(); }

__attribute__((constructor)) static void macboxCompatInit(void) {
    installFoundation();
    _dyld_register_func_for_add_image(onAddImage);  // also called for already-loaded images
    if (getenv("MACBOX_COMPAT_VERBOSE")) fprintf(stderr, "macbox compat loaded\n");
}

static void installAppKit(void) {
    static int done;
    if (done || !objc_getClass("NSApplication")) return;
    done = 1;
    addClassMethod(objc_getClass("NSButton"), @selector(buttonWithTitle:target:action:), (IMP)buttonWithTitle, "@@:@@:");
    addClassMethod(objc_getClass("NSTextField"), @selector(labelWithString:), (IMP)labelWithString, "@@:@");
    addClassMethod(objc_getClass("NSTextField"), @selector(wrappingLabelWithString:), (IMP)labelWithString, "@@:@");
    addClassMethod(objc_getClass("NSTextField"), @selector(textFieldWithString:), (IMP)textFieldWithString, "@@:@");
    addClassMethod(objc_getClass("NSSlider"), @selector(sliderWithValue:minValue:maxValue:target:action:), (IMP)sliderWithValue, "@@:ddd@:");
    addInstanceMethod(objc_getClass("NSGraphicsContext"), @selector(CGContext), (IMP)graphicsCGContext, "^v@:");
    addInstanceMethod(objc_getClass("NSTableView"), @selector(makeViewWithIdentifier:owner:), (IMP)makeViewNil, "@@:@@");
    addInstanceMethod(objc_getClass("NSTableColumn"), @selector(setTitle:), (IMP)columnSetTitle, "v@:@");
    addInstanceMethod(objc_getClass("NSTableColumn"), @selector(title), (IMP)columnTitle, "@@:");
    addClassMethod(objc_getClass("NSFont"), @selector(systemFontOfSize:weight:), (IMP)systemFontWeight, "@@:dd");
    for (NSString *n in @[@"systemBlueColor", @"systemRedColor", @"systemGreenColor", @"systemOrangeColor",
                          @"systemGrayColor", @"labelColor", @"secondaryLabelColor", @"windowBackgroundColor"])
        addClassMethod(objc_getClass("NSColor"), NSSelectorFromString(n), (IMP)colorFallback, "@@:");
}

static void installFoundation(void) {
    Class cfg = NSClassFromString(@"NSURLSessionConfiguration");
    addClassMethod(cfg, @selector(ephemeralSessionConfiguration), (IMP)ephemeralConfig, "@@:");
    addInstanceMethod(NSClassFromString(@"NSURLSession"), @selector(finishTasksAndInvalidate), (IMP)finishTasks, "v@:");
    addClassMethod([NSKeyedUnarchiver class], @selector(unarchivedObjectOfClasses:fromData:error:), (IMP)unarchivedOfClasses, "@@:@@^@");
    addInstanceMethod([NSDictionary class], @selector(writeToURL:error:), (IMP)writeToURLError, "c@:@^@");
    addInstanceMethod([NSArray class], @selector(writeToURL:error:), (IMP)writeToURLError, "c@:@^@");
}
