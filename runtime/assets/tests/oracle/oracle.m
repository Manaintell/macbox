// Pixel oracle: render a named catalog image at an exact pixel scale with
// macOS's own AppKit/CoreUI (public API only), write straight-alpha RGBA PNG.
// usage: oracle <bundle> <name> <scale> <out.png> [dark]
#import <AppKit/AppKit.h>
int main(int argc, char **argv) { @autoreleasepool {
  NSBundle *b = [NSBundle bundleWithPath:@(argv[1])];
  NSImage *img = [b imageForResource:@(argv[2])];
  if (!img) { fprintf(stderr, "no image\n"); return 2; }
  double s = atof(argv[3]);
  if (argc > 5) [NSAppearance setCurrentAppearance:[NSAppearance appearanceNamed:NSAppearanceNameDarkAqua]];
  NSSize sz = img.size; NSInteger w = llround(sz.width * s), h = llround(sz.height * s);
  NSRect r = NSMakeRect(0, 0, sz.width, sz.height);
  NSAffineTransform *t = [NSAffineTransform transform]; [t scaleBy:s];
  CGImageRef cg = [img CGImageForProposedRect:&r context:nil hints:@{NSImageHintCTM: t}];
  if (!cg) { fprintf(stderr, "no cgimage\n"); return 3; }
  fprintf(stderr, "cg %zux%zu bpc=%zu want %ldx%ld\n", CGImageGetWidth(cg), CGImageGetHeight(cg), CGImageGetBitsPerComponent(cg), (long)w, (long)h);
  NSBitmapImageRep *out = [[NSBitmapImageRep alloc] initWithCGImage:cg];
  NSData *png = [out representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
  if (!png) { fprintf(stderr, "png nil\n"); return 4; }
  if (![png writeToFile:@(argv[4]) atomically:NO]) { fprintf(stderr, "write failed\n"); return 5; }
  printf("%zu %zu\n", CGImageGetWidth(cg), CGImageGetHeight(cg));
}}
