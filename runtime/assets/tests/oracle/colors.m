#import <AppKit/AppKit.h>
int main(int argc, char **argv) { @autoreleasepool {
  NSBundle *b = [NSBundle bundleWithPath:@(argv[1])];
  for (NSString *n in @[@"BrandColor", @"WideColor", @"InkColor"]) {
    NSColor *c = [NSColor colorNamed:n bundle:b];
    for (NSString *ap in @[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]) {
      __block NSColor *s;
      [[NSAppearance appearanceNamed:ap] performAsCurrentDrawingAppearance:^{ s = [c colorUsingColorSpace:NSColorSpace.sRGBColorSpace]; }];
      printf("%s %s %.4f %.4f %.4f %.4f (%s)\n", n.UTF8String, ap.UTF8String, s.redComponent, s.greenComponent, s.blueComponent, s.alphaComponent, c ? "found" : "nil");
    }
  }
  NSImage *g = [b imageForResource:@"Glyph"]; printf("Glyph template=%d\n", g.isTemplate);
  NSImage *l = [b imageForResource:@"Logo"]; printf("Logo size %.0fx%.0f reps=%lu\n", l.size.width, l.size.height, (unsigned long)l.representations.count);
}}
