// appkit_assets.m - AppKit test app for asset-catalog lookups under Darling.
// Shows catalog images (NSImage imageNamed:) and named colours (NSColor colorNamed:)
// and prints one PROBE line per lookup. Never calls a selector the class lacks.
#import <AppKit/AppKit.h>
#include <objc/runtime.h>
#include <stdio.h>
#include <stdlib.h>

@interface Swatch : NSView
@property (strong) NSColor *fill;
@end
@implementation Swatch
- (void)drawRect:(NSRect)r { [(self.fill ?: [NSColor colorWithCalibratedWhite:0.85 alpha:1]) set]; NSRectFill(self.bounds);
  if (!self.fill) { [[NSColor redColor] set]; NSFrameRect(self.bounds); } }
@end

static NSImage *probeImage(NSString *n) {
  NSImage *i = [NSImage imageNamed:n];
  printf("PROBE NSImage imageNamed:%s -> %s", n.UTF8String, i ? "found" : "nil");
  if (i) printf(" size=%.0fx%.0f reps=%lu template=%d", i.size.width, i.size.height, (unsigned long)i.representations.count,
                [i respondsToSelector:@selector(isTemplate)] ? (int)[i isTemplate] : -1);
  printf("\n");
  return i;
}
static NSColor *probeColor(NSString *n) {
  if (![NSColor respondsToSelector:@selector(colorNamed:)]) { printf("PROBE NSColor colorNamed:%s -> unsupported (no selector)\n", n.UTF8String); return nil; }
  NSColor *c = [NSColor performSelector:@selector(colorNamed:) withObject:n]; // not declared in Darling's AppKit headers
  if (c) { CGFloat r = 0, g = 0, b = 0, a = 0;
    @try { [c getRed:&r green:&g blue:&b alpha:&a]; } @catch (id e) { r = g = b = a = -1; } // Cocotron NSColor_CGColor supports getRed:
    printf("PROBE NSColor colorNamed:%s -> %.3f %.3f %.3f %.3f (%s)\n", n.UTF8String, r, g, b, a, object_getClassName(c)); }
  else printf("PROBE NSColor colorNamed:%s -> nil\n", n.UTF8String);
  return c;
}

@interface Quit : NSObject @end
@implementation Quit
- (void)quit:(NSTimer *)t { [NSApp terminate:nil]; }
@end

int main(void) { @autoreleasepool {
  setbuf(stdout, NULL);
  [NSApplication sharedApplication];
  printf("PROBE respondsTo +[NSImage imageNamed:]=%d +[NSColor colorNamed:]=%d +[NSColor colorNamed:bundle:]=%d\n",
         [NSImage respondsToSelector:@selector(imageNamed:)], [NSColor respondsToSelector:@selector(colorNamed:)],
         [NSColor respondsToSelector:@selector(colorNamed:bundle:)]);
  printf("PROBE appearance env=%s bundle=%s\n", getenv("MACBOX_APPEARANCE") ?: "(unset)", [[[NSBundle mainBundle] bundlePath] UTF8String]);
  NSWindow *w = [[NSWindow alloc] initWithContentRect:NSMakeRect(60, 60, 520, 330)
      styleMask:(NSWindowStyleMaskTitled | NSWindowStyleMaskClosable) backing:NSBackingStoreBuffered defer:NO];
  [w setTitle:[NSString stringWithFormat:@"macbox assets AppKit (%s)", getenv("MACBOX_APPEARANCE") ?: "default"]];
  NSView *cv = [w contentView];
  NSArray *imgs = @[@"Logo", @"Badge", @"Glyph", @"Device"];
  for (NSUInteger k = 0; k < imgs.count; k++) {
    NSImageView *iv = [[NSImageView alloc] initWithFrame:NSMakeRect(20 + 125 * k, 200, 110, 110)];
    NSImage *im = probeImage(imgs[k]);
    if (im) [iv setImage:im];
    [cv addSubview:iv];
    NSTextField *t = [[NSTextField alloc] initWithFrame:NSMakeRect(20 + 125 * k, 175, 110, 20)];
    [t setStringValue:[NSString stringWithFormat:@"%@%@", imgs[k], im ? @"" : @" (nil)"]]; [t setEditable:NO]; [t setBezeled:NO]; [t setDrawsBackground:NO];
    [cv addSubview:t];
  }
  NSArray *cols = @[@"BrandColor", @"WideColor", @"InkColor"];
  for (NSUInteger k = 0; k < cols.count; k++) {
    Swatch *s = [[Swatch alloc] initWithFrame:NSMakeRect(20 + 165 * k, 50, 150, 90)];
    s.fill = probeColor(cols[k]);
    [cv addSubview:s];
    NSTextField *t = [[NSTextField alloc] initWithFrame:NSMakeRect(20 + 165 * k, 22, 150, 20)];
    [t setStringValue:[NSString stringWithFormat:@"%@%@", cols[k], s.fill ? @"" : @" (none)"]]; [t setEditable:NO]; [t setBezeled:NO]; [t setDrawsBackground:NO];
    [cv addSubview:t];
  }
  [w makeKeyAndOrderFront:nil];
  puts("appkit_assets: window shown");
  [NSTimer scheduledTimerWithTimeInterval:120 target:[Quit new] selector:@selector(quit:) userInfo:nil repeats:NO];
  [NSApp run];
} return 0; }
