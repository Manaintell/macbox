/* Minimal AppKit app written against the Objective-C runtime C API, so it needs NO Apple SDK
 * headers: every declaration it uses is spelled out below. Build (x86_64 Mach-O):
 *   clang --target=x86_64-apple-macos11 -c hello_appkit.c -o hello.o
 *   /usr/lib/llvm-18/bin/ld64.lld -arch x86_64 -platform_version macos 11.0 11.0 -syslibroot /usr/libexec/darling \
 *     -lSystem -lobjc -framework AppKit -framework Foundation -o MacboxHello hello.o
 */
typedef void *id;
typedef void *SEL;
typedef void *Class;
typedef void (*IMP)(void);
typedef struct { double x, y, w, h; } Rect;

extern Class objc_getClass(const char *);
extern SEL sel_registerName(const char *);
extern id objc_msgSend(id, SEL, ...);
extern Class objc_allocateClassPair(Class, const char *, unsigned long);
extern void objc_registerClassPair(Class);
extern signed char class_addMethod(Class, SEL, IMP, const char *);
extern long write(int, const void *, unsigned long);
extern unsigned long strlen(const char *);

#define S(n) sel_registerName(n)
#define C(n) ((id)objc_getClass(n))
#define MSG(ret, ...) ((ret(*)(id, SEL, ##__VA_ARGS__))objc_msgSend)

static void say(const char *m) { write(1, m, strlen(m)); write(1, "\n", 1); }
static id str(const char *s) { return MSG(id, const char *)(C("NSString"), S("stringWithUTF8String:"), s); }

static int clicks = 0;
static void on_click(id self, SEL _cmd, id sender) {
    (void)self; (void)_cmd; (void)sender;
    clicks++;
    say("MACBOX_HELLO: button clicked");
}

int main(void) {
    say("MACBOX_HELLO: starting");
    id pool = MSG(id)(MSG(id)(C("NSAutoreleasePool"), S("alloc")), S("init"));
    id app = MSG(id)(C("NSApplication"), S("sharedApplication"));
    MSG(signed char, long)(app, S("setActivationPolicy:"), 0);

    Class tgt = objc_allocateClassPair(objc_getClass("NSObject"), "MacboxTarget", 0);
    class_addMethod(tgt, S("clicked:"), (IMP)on_click, "v@:@");
    objc_registerClassPair(tgt);
    id target = MSG(id)(MSG(id)((id)tgt, S("alloc")), S("init"));

    Rect r = {0, 0, 480, 300};
    id win = MSG(id)(C("NSWindow"), S("alloc"));
    win = MSG(id, Rect, unsigned long, unsigned long, signed char)(
        win, S("initWithContentRect:styleMask:backing:defer:"), r, 1 | 2 | 4, 2, 0);
    MSG(void, id)(win, S("setTitle:"), str("macbox on Linux (Darling)"));

    id content = MSG(id)(win, S("contentView"));
    Rect lr = {40, 210, 400, 30};
    id label = MSG(id)(C("NSTextField"), S("alloc"));
    label = MSG(id, Rect)(label, S("initWithFrame:"), lr);
    MSG(void, id)(label, S("setStringValue:"), str("Hello from AppKit, built and run on Linux"));
    MSG(void, signed char)(label, S("setEditable:"), 0);
    MSG(void, signed char)(label, S("setBezeled:"), 0);
    MSG(void, id)(content, S("addSubview:"), label);

    Rect br = {160, 100, 160, 50};
    id button = MSG(id)(C("NSButton"), S("alloc"));
    button = MSG(id, Rect)(button, S("initWithFrame:"), br);
    MSG(void, id)(button, S("setTitle:"), str("Tap me"));
    MSG(void, unsigned long)(button, S("setBezelStyle:"), 1);
    MSG(void, id)(button, S("setTarget:"), target);
    MSG(void, SEL)(button, S("setAction:"), S("clicked:"));
    MSG(void, id)(content, S("addSubview:"), button);

    MSG(void)(win, S("center"));
    MSG(void, id)(win, S("makeKeyAndOrderFront:"), (id)0);
    MSG(void, signed char)(app, S("activateIgnoringOtherApps:"), 1);
    say("MACBOX_HELLO: window shown");
    MSG(void)(app, S("run"));
    (void)pool;
    return 0;
}
