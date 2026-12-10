// hello_appkit.m - minimal AppKit GUI app for Darling, compiled on Linux WITHOUT any
// Apple SDK: every class/method we use is declared by hand below. The real
// implementations come from Darling's (Cocotron-based) AppKit/Foundation at runtime.
//
// Build (Linux, clang 18 + lld; see ../build-demo.sh):
//   clang-18 --target=x86_64-apple-macos11 -fuse-ld=lld -nostdlib \
//     -isysroot /usr/libexec/darling -fno-objc-arc -Wno-objc-root-class \
//     -F/usr/libexec/darling/System/Library/Frameworks -L/usr/libexec/darling/usr/lib \
//     -framework AppKit -framework Foundation -framework CoreFoundation -lobjc -lSystem \
//     -o hello_appkit hello_appkit.m
//
// UI: a label, an editable text field, a "Copy text" button (copies the field
// into the label and logs to stdout) and a click counter, so injected input has
// a visible AND a machine-readable effect.

typedef signed char BOOL;
typedef long NSInteger;
typedef unsigned long NSUInteger;
typedef double CGFloat;
typedef struct { CGFloat x, y; } NSPoint;
typedef struct { CGFloat width, height; } NSSize;
typedef struct { NSPoint origin; NSSize size; } NSRect;
static NSRect R(CGFloat x, CGFloat y, CGFloat w, CGFloat h) { NSRect r = {{x, y}, {w, h}}; return r; }
typedef struct objc_selector *SEL;

int printf(const char *, ...);
int fflush(void *);
extern void *__stdoutp;

__attribute__((objc_root_class))
@interface NSObject { void *isa; }
+ (id)alloc;
+ (id)new;
- (id)init;
- (id)retain;
- (void)release;
- (id)autorelease;
@end

@interface NSString : NSObject
+ (id)stringWithFormat:(NSString *)fmt, ...;
- (const char *)UTF8String;
- (NSUInteger)length;
@end

@interface NSAutoreleasePool : NSObject
@end

@interface NSResponder : NSObject
@end

@interface NSView : NSResponder
- (id)initWithFrame:(NSRect)frame;
- (void)addSubview:(NSView *)v;
@end

@interface NSControl : NSView
- (void)setStringValue:(NSString *)s;
- (NSString *)stringValue;
- (void)setTarget:(id)t;
- (void)setAction:(SEL)a;
@end

@interface NSTextField : NSControl
- (void)setEditable:(BOOL)b;
- (void)setSelectable:(BOOL)b;
- (void)setBezeled:(BOOL)b;
- (void)setDrawsBackground:(BOOL)b;
@end

@interface NSButton : NSControl
- (void)setTitle:(NSString *)t;
- (void)setBezelStyle:(NSUInteger)s;
@end

@interface NSWindow : NSResponder
- (id)initWithContentRect:(NSRect)r styleMask:(NSUInteger)m backing:(NSUInteger)b defer:(BOOL)d;
- (void)setTitle:(NSString *)t;
- (NSView *)contentView;
- (void)makeKeyAndOrderFront:(id)sender;
- (NSInteger)windowNumber;
- (BOOL)makeFirstResponder:(NSResponder *)r;
@end

@interface NSApplication : NSResponder
+ (NSApplication *)sharedApplication;
- (BOOL)setActivationPolicy:(NSInteger)p;
- (void)activateIgnoringOtherApps:(BOOL)f;
- (void)run;
@end

@interface Controller : NSObject {
@public
  NSTextField *label, *input, *counter;
  int clicks;
}
- (void)copyText:(id)sender;
@end

@implementation Controller
- (void)copyText:(id)sender {
  clicks++;
  NSString *v = [input stringValue];
  [label setStringValue:[NSString stringWithFormat:@"You typed: %@", v]];
  [counter setStringValue:[NSString stringWithFormat:@"Button clicks: %d", clicks]];
  printf("MACBOX_EVENT button-click count=%d text=\"%s\"\n", clicks, [v UTF8String]);
  fflush(__stdoutp);
}
@end

int main(void) {
  NSAutoreleasePool *pool = [NSAutoreleasePool new];
  NSApplication *app = [NSApplication sharedApplication];
  [app setActivationPolicy:0 /* NSApplicationActivationPolicyRegular */];

  // styleMask: Titled|Closable|Miniaturizable|Resizable = 1|2|4|8
  NSWindow *w = [[NSWindow alloc] initWithContentRect:R(80, 80, 560, 300)
                                            styleMask:15 backing:2 /* buffered */ defer:0];
  [w setTitle:@"macbox AppKit demo"];

  Controller *c = [Controller new];

  NSTextField *title = [[NSTextField alloc] initWithFrame:R(20, 250, 520, 24)];
  [title setStringValue:@"Hello from AppKit (Darling) on headless Linux"];
  [title setEditable:0]; [title setBezeled:0]; [title setDrawsBackground:0];
  [[w contentView] addSubview:title];

  c->input = [[NSTextField alloc] initWithFrame:R(20, 200, 360, 26)];
  [c->input setStringValue:@""];
  [c->input setEditable:1];
  [[w contentView] addSubview:c->input];

  NSButton *b = [[NSButton alloc] initWithFrame:R(400, 196, 140, 34)];
  [b setTitle:@"Copy text"];
  [b setBezelStyle:1 /* rounded */];
  [b setTarget:c];
  [b setAction:@selector(copyText:)];
  [[w contentView] addSubview:b];

  c->label = [[NSTextField alloc] initWithFrame:R(20, 140, 520, 24)];
  [c->label setStringValue:@"You typed: (nothing yet)"];
  [c->label setEditable:0]; [c->label setBezeled:0]; [c->label setDrawsBackground:0];
  [[w contentView] addSubview:c->label];

  c->counter = [[NSTextField alloc] initWithFrame:R(20, 100, 520, 24)];
  [c->counter setStringValue:@"Button clicks: 0"];
  [c->counter setEditable:0]; [c->counter setBezeled:0]; [c->counter setDrawsBackground:0];
  [[w contentView] addSubview:c->counter];

  [w makeKeyAndOrderFront:0];
  [w makeFirstResponder:c->input];
  [app activateIgnoringOtherApps:1];
  printf("MACBOX_EVENT window-shown number=%ld\n", (long)[w windowNumber]);
  fflush(__stdoutp);
  [app run];
  [pool release];
  return 0;
}
