// cg_fill_probe.m - isolates the uikit_bitmap_context crash from UIKit: CoreGraphics alone.
// argv[1] selects the bitmap format; each case fills a 4x3 rect in an 8x6 context, as the test does.
#include <CoreGraphics/CoreGraphics.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
int main(int argc, char **argv)
{
	setbuf(stdout, NULL);
	const char *mode = argc > 1 ? argv[1] : "host-skipfirst";
	CGBitmapInfo info = kCGBitmapByteOrder32Host | kCGImageAlphaNoneSkipFirst;
	if (!strcmp(mode, "host-premulfirst")) info = kCGBitmapByteOrder32Host | kCGImageAlphaPremultipliedFirst;
	if (!strcmp(mode, "default-skipfirst")) info = kCGImageAlphaNoneSkipFirst;
	if (!strcmp(mode, "default-premullast")) info = kCGImageAlphaPremultipliedLast;
	if (!strcmp(mode, "little-premulfirst")) info = kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst;
	CGColorSpaceRef space = CGColorSpaceCreateDeviceRGB();
	CGContextRef c = CGBitmapContextCreate(NULL, 8, 6, 8, 32, space, info);
	printf("%s: info 0x%x context %p\n", mode, (unsigned)info, (void *)c);
	if (!c) return 3;
	if (argc > 2 && !strcmp(argv[2], "ctm")) { CGContextTranslateCTM(c, 0, 6); CGContextScaleCTM(c, 2, -2); }
	CGContextSetRGBFillColor(c, 0, 0, 1, 1);
	printf("fill...\n");
	CGContextFillRect(c, CGRectMake(0, 0, 4, 3));
	unsigned char *b = CGBitmapContextGetData(c);
	printf("filled; first pixel %02x %02x %02x %02x\n", b[0], b[1], b[2], b[3]);
	return 0;
}
