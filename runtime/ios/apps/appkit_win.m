// AppKit baseline (no UIKit): proves Linux clang + ld64.lld + Darling AppKit (Cocotron/X11) put pixels on Xvfb.
#import <AppKit/AppKit.h>
#include <stdio.h>
@interface Quit : NSObject
- (void)quit:(NSTimer *)t;
@end
@implementation Quit
- (void)quit:(NSTimer *)t { puts("appkit_win: timer fired, terminating"); [NSApp terminate:nil]; }
@end
int main(void) { @autoreleasepool {
  setbuf(stdout, NULL);
  [NSApplication sharedApplication];
  NSWindow *w = [[NSWindow alloc] initWithContentRect:NSMakeRect(100, 100, 420, 260)
      styleMask:(NSWindowStyleMaskTitled | NSWindowStyleMaskClosable) backing:NSBackingStoreBuffered defer:NO];
  [w setTitle:@"macbox AppKit baseline"];
  NSTextField *t = [[NSTextField alloc] initWithFrame:NSMakeRect(40, 190, 360, 24)];
  [t setStringValue:@"Hello from AppKit in an E2B sandbox"]; [t setEditable:NO]; [t setBezeled:NO];
  [[w contentView] addSubview:t];
  [w makeKeyAndOrderFront:nil];
  puts("appkit_win: window shown");
  Quit *q = [Quit new];
  [NSTimer scheduledTimerWithTimeInterval:60 target:q selector:@selector(quit:) userInfo:nil repeats:NO];
  [NSApp run];
} return 0; }
