// MacboxUIKitSymbols.m - compiled INTO UIKit.framework by runtime/uikit/build-uikit.sh.
//
// +[UIImage systemImageNamed:] (SF Symbols). No Apple artwork is shipped. On the first call:
//   1. if runtime/fonts' libmacbox-fonts.dylib is already loaded (DYLD_INSERT_LIBRARIES) or is
//      installed at $MACBOX_FONTS_HOME/lib (default /usr/local/share/macbox-fonts; loaded here with
//      dlopen), its SF Symbols methods are used: 6,187 symbol names mapped to open icon fonts
//      (Phosphor, Tabler; see runtime/fonts/README.md);
//   2. otherwise a small built-in set of vector glyphs drawn here (star, house, person, gear,
//      magnifyingglass, ellipsis, clock, heart, book, bookmark, photo, list.bullet, plus, trash,
//      arrow.down, square, circle, checkmark), matched by name prefix, as template images; any
//      other name gets a rounded-square placeholder, so tab bars never come out empty.
// MACBOX_SYMBOLS_DISABLE=1 skips the shim; MACBOX_UIKIT_TRACE=image prints the choice.
#import "MacboxUIKitInternal.h"
#import <UIKit/UIImageView.h>
#include <dlfcn.h>

static void MBPathGlyph(CGContextRef c, NSString *n, BOOL fill)
{
	// 24 x 24 unit box, y down
	CGContextSetLineWidth(c, 2);
	CGContextSetLineCap(c, kCGLineCapRound);
	CGContextSetLineJoin(c, kCGLineJoinRound);
	CGContextBeginPath(c);
	if ([n hasPrefix:@"star"]) {
		for (int i = 0; i < 10; i++) {
			double a = -M_PI / 2 + i * M_PI / 5, r = i % 2 ? 4.6 : 10.5;
			CGFloat x = 12 + r * cos(a), y = 12.8 + r * sin(a);
			if (i == 0) CGContextMoveToPoint(c, x, y); else CGContextAddLineToPoint(c, x, y);
		}
		CGContextClosePath(c);
	} else if ([n hasPrefix:@"house"]) {
		CGContextMoveToPoint(c, 2, 12); CGContextAddLineToPoint(c, 12, 3); CGContextAddLineToPoint(c, 22, 12);
		CGContextAddLineToPoint(c, 19, 12); CGContextAddLineToPoint(c, 19, 21); CGContextAddLineToPoint(c, 5, 21);
		CGContextAddLineToPoint(c, 5, 12); CGContextClosePath(c);
	} else if ([n hasPrefix:@"person"]) {
		BOOL circle = [n rangeOfString:@"circle"].location != NSNotFound;
		if (circle && !fill) { CGContextAddEllipseInRect(c, CGRectMake(2, 2, 20, 20)); CGContextStrokePath(c); CGContextBeginPath(c); }
		CGContextAddEllipseInRect(c, circle ? CGRectMake(8.5, 6, 7, 7) : CGRectMake(7.5, 2.5, 9, 9));
		if (circle) { CGContextMoveToPoint(c, 5.5, 19); CGContextAddCurveToPoint(c, 7, 14.5, 17, 14.5, 18.5, 19); }
		else { CGContextMoveToPoint(c, 3, 22); CGContextAddCurveToPoint(c, 3, 14, 21, 14, 21, 22); CGContextClosePath(c); }
		if (circle && fill) { CGContextBeginPath(c); CGContextAddEllipseInRect(c, CGRectMake(2, 2, 20, 20)); CGContextFillPath(c);
			CGContextSetBlendMode(c, kCGBlendModeClear); CGContextBeginPath(c); CGContextAddEllipseInRect(c, CGRectMake(8.5, 6, 7, 7));
			CGContextFillPath(c); CGContextBeginPath(c); CGContextMoveToPoint(c, 5.5, 19); CGContextAddCurveToPoint(c, 7, 14, 17, 14, 18.5, 19);
			CGContextSetLineWidth(c, 2.5); CGContextStrokePath(c); CGContextSetBlendMode(c, kCGBlendModeNormal); return; }
	} else if ([n hasPrefix:@"gear"]) {
		for (int i = 0; i < 8; i++) {
			double a = i * M_PI / 4;
			CGContextMoveToPoint(c, 12 + 7 * cos(a), 12 + 7 * sin(a));
			CGContextAddLineToPoint(c, 12 + 10.5 * cos(a), 12 + 10.5 * sin(a));
		}
		CGContextSetLineWidth(c, 3.2); CGContextStrokePath(c); CGContextBeginPath(c);
		CGContextAddEllipseInRect(c, CGRectMake(5, 5, 14, 14));
		CGContextSetLineWidth(c, 2.6); CGContextStrokePath(c); CGContextBeginPath(c);
		CGContextAddEllipseInRect(c, CGRectMake(9.5, 9.5, 5, 5)); CGContextSetLineWidth(c, 2);
		CGContextStrokePath(c); return;
	} else if ([n hasPrefix:@"magnifyingglass"]) {
		CGContextAddEllipseInRect(c, CGRectMake(3, 3, 13, 13));
		CGContextMoveToPoint(c, 14.5, 14.5); CGContextAddLineToPoint(c, 21, 21);
		CGContextSetLineWidth(c, 2.5); CGContextStrokePath(c); return;
	} else if ([n hasPrefix:@"ellipsis"]) {
		for (int i = 0; i < 3; i++) CGContextAddEllipseInRect(c, CGRectMake(3 + i * 7.5, 10, 3.6, 3.6));
		CGContextFillPath(c); return;
	} else if ([n hasPrefix:@"clock"]) {
		CGContextAddEllipseInRect(c, CGRectMake(2, 2, 20, 20));
		if (fill) { CGContextFillPath(c); CGContextSetBlendMode(c, kCGBlendModeClear); CGContextBeginPath(c); }
		CGContextMoveToPoint(c, 12, 6); CGContextAddLineToPoint(c, 12, 12); CGContextAddLineToPoint(c, 16, 14.5);
		CGContextStrokePath(c); CGContextSetBlendMode(c, kCGBlendModeNormal); return;
	} else if ([n hasPrefix:@"heart"]) {
		CGContextMoveToPoint(c, 12, 21);
		CGContextAddCurveToPoint(c, 2, 14, 1, 8, 4.5, 5); CGContextAddCurveToPoint(c, 7.5, 2.5, 11, 4, 12, 7);
		CGContextAddCurveToPoint(c, 13, 4, 16.5, 2.5, 19.5, 5); CGContextAddCurveToPoint(c, 23, 8, 22, 14, 12, 21);
		CGContextClosePath(c);
	} else if ([n hasPrefix:@"bookmark"]) {
		CGContextMoveToPoint(c, 6, 3); CGContextAddLineToPoint(c, 18, 3); CGContextAddLineToPoint(c, 18, 21);
		CGContextAddLineToPoint(c, 12, 16.5); CGContextAddLineToPoint(c, 6, 21); CGContextClosePath(c);
	} else if ([n hasPrefix:@"book"]) {
		CGContextMoveToPoint(c, 12, 6); CGContextAddCurveToPoint(c, 9, 4, 5, 4, 2, 5); CGContextAddLineToPoint(c, 2, 20);
		CGContextAddCurveToPoint(c, 5, 19, 9, 19, 12, 21); CGContextAddCurveToPoint(c, 15, 19, 19, 19, 22, 20);
		CGContextAddLineToPoint(c, 22, 5); CGContextAddCurveToPoint(c, 19, 4, 15, 4, 12, 6); CGContextClosePath(c);
		if (fill) { CGContextFillPath(c); return; }
		CGContextMoveToPoint(c, 12, 6); CGContextAddLineToPoint(c, 12, 21);
		CGContextStrokePath(c); return;
	} else if ([n hasPrefix:@"photo"]) {
		MBAddRoundedRect(c, CGRectMake(2, 4, 20, 16), 3);
		CGContextStrokePath(c); CGContextBeginPath(c);
		CGContextMoveToPoint(c, 3, 18); CGContextAddLineToPoint(c, 9, 11); CGContextAddLineToPoint(c, 14, 16);
		CGContextAddLineToPoint(c, 17, 13); CGContextAddLineToPoint(c, 21, 18); CGContextClosePath(c); CGContextFillPath(c);
		CGContextBeginPath(c); CGContextAddEllipseInRect(c, CGRectMake(15, 7, 3.5, 3.5)); CGContextFillPath(c); return;
	} else if ([n hasPrefix:@"list"]) {
		for (int i = 0; i < 3; i++) {
			CGContextAddEllipseInRect(c, CGRectMake(2.5, 4.5 + i * 6.5, 3, 3));
		}
		CGContextFillPath(c); CGContextBeginPath(c);
		for (int i = 0; i < 3; i++) { CGContextMoveToPoint(c, 9, 6 + i * 6.5); CGContextAddLineToPoint(c, 21.5, 6 + i * 6.5); }
		CGContextStrokePath(c); return;
	} else if ([n hasPrefix:@"plus"]) {
		CGContextMoveToPoint(c, 12, 4); CGContextAddLineToPoint(c, 12, 20); CGContextMoveToPoint(c, 4, 12); CGContextAddLineToPoint(c, 20, 12);
		CGContextSetLineWidth(c, 2.5); CGContextStrokePath(c); return;
	} else if ([n hasPrefix:@"trash"]) {
		CGContextMoveToPoint(c, 3, 6); CGContextAddLineToPoint(c, 21, 6); CGContextMoveToPoint(c, 9, 6); CGContextAddLineToPoint(c, 9.5, 3);
		CGContextAddLineToPoint(c, 14.5, 3); CGContextAddLineToPoint(c, 15, 6); CGContextStrokePath(c); CGContextBeginPath(c);
		CGContextMoveToPoint(c, 5.5, 6); CGContextAddLineToPoint(c, 6.5, 21); CGContextAddLineToPoint(c, 17.5, 21); CGContextAddLineToPoint(c, 18.5, 6);
	} else if ([n hasPrefix:@"arrow.down"]) {
		BOOL circle = [n rangeOfString:@"circle"].location != NSNotFound;
		if (circle) { CGContextAddEllipseInRect(c, CGRectMake(2, 2, 20, 20)); if (fill) { CGContextFillPath(c); CGContextSetBlendMode(c, kCGBlendModeClear); } else CGContextStrokePath(c); CGContextBeginPath(c); }
		CGContextMoveToPoint(c, 12, circle ? 6.5 : 3); CGContextAddLineToPoint(c, 12, circle ? 17 : 20);
		CGContextMoveToPoint(c, circle ? 7.5 : 5, circle ? 12.5 : 13); CGContextAddLineToPoint(c, 12, circle ? 17 : 20); CGContextAddLineToPoint(c, circle ? 16.5 : 19, circle ? 12.5 : 13);
		CGContextSetLineWidth(c, 2.4); CGContextStrokePath(c); CGContextSetBlendMode(c, kCGBlendModeNormal); return;
	} else if ([n hasPrefix:@"checkmark"]) {
		CGContextMoveToPoint(c, 4, 12.5); CGContextAddLineToPoint(c, 9.5, 18); CGContextAddLineToPoint(c, 20, 6);
		CGContextSetLineWidth(c, 2.6); CGContextStrokePath(c); return;
	} else if ([n hasPrefix:@"circle"]) {
		CGContextAddEllipseInRect(c, CGRectMake(2, 2, 20, 20));
	} else {
		MBAddRoundedRect(c, CGRectMake(3, 3, 18, 18), 4);
	}
	if (fill) CGContextFillPath(c); else CGContextStrokePath(c);
}

// A template image of the glyph `name` (an SF Symbol name), `points` points square.
UIImage *MBGlyphImage(NSString *name, CGFloat points)
{
	const int scale = 2;
	size_t px = (size_t)ceil(points * scale);
	CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
	CGContextRef c = CGBitmapContextCreate(NULL, px, px, 8, px * 4, cs, kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
	CGColorSpaceRelease(cs);
	if (c == NULL) return nil;
	CGContextTranslateCTM(c, 0, px);
	CGContextScaleCTM(c, px / 24.0, -(double)px / 24.0);
	CGContextSetRGBFillColor(c, 0, 0, 0, 1);
	CGContextSetRGBStrokeColor(c, 0, 0, 0, 1);
	MBPathGlyph(c, name, [name hasSuffix:@".fill"] || [name rangeOfString:@".fill."].location != NSNotFound);
	CGImageRef img = CGBitmapContextCreateImage(c);
	CGContextRelease(c);
	UIImage *u = [[UIImage alloc] initWithCGImage:img scale:scale orientation:UIImageOrientationUp];
	CGImageRelease(img);
	return [u imageWithRenderingMode:UIImageRenderingModeAlwaysTemplate];
}

static UIImage *MBFallbackSymbol(id cls, SEL _cmd, NSString *name)
{
	if ([name length] == 0) return nil;
	if (MacboxUIKitTrace("image")) fprintf(stderr, "[uikit-image] systemImageNamed:%s -> built-in glyph\n", [name UTF8String]);
	return MBGlyphImage(name, 22);
}
static UIImage *MBFallbackSymbol2(id cls, SEL _cmd, NSString *name, id extra) { return MBFallbackSymbol(cls, _cmd, name); }
static UIImage *MBFallbackSymbol3(id cls, SEL _cmd, NSString *name, id a, id b) { return MBFallbackSymbol(cls, _cmd, name); }

static BOOL gSymbolsEnsured;
static void MBEnsureSymbols(void)
{
	if (gSymbolsEnsured) return;
	gSymbolsEnsured = YES;
	Class meta = object_getClass([UIImage class]);
	SEL one = @selector(systemImageNamed:);
	BOOL have = class_getInstanceMethod(meta, one) != NULL;
	const char *how = "shim (already loaded)";
	if (!have && !getenv("MACBOX_SYMBOLS_DISABLE")) {
		const char *home = getenv("MACBOX_FONTS_HOME");
		NSString *dir = home && *home ? [NSString stringWithUTF8String:home] : @"/usr/local/share/macbox-fonts";
		NSString *path = [@"/Volumes/SystemRoot" stringByAppendingString:[dir stringByAppendingPathComponent:@"lib/libmacbox-fonts.dylib"]];
		if ([[NSFileManager defaultManager] fileExistsAtPath:path] && dlopen([path fileSystemRepresentation], RTLD_NOW | RTLD_GLOBAL)) how = "shim (dlopen)";
		have = class_getInstanceMethod(meta, one) != NULL;
	}
	if (!have) {
		how = "built-in glyphs";
		class_addMethod(meta, one, (IMP)MBFallbackSymbol, "@@:@");
		class_addMethod(meta, @selector(systemImageNamed:withConfiguration:), (IMP)MBFallbackSymbol2, "@@:@@");
		class_addMethod(meta, @selector(systemImageNamed:compatibleWithTraitCollection:), (IMP)MBFallbackSymbol2, "@@:@@");
		class_addMethod(meta, @selector(systemImageNamed:withConfiguration:compatibleWithTraitCollection:), (IMP)MBFallbackSymbol3, "@@:@@@");
	}
	if (MacboxUIKitTrace("image")) fprintf(stderr, "[uikit-image] SF Symbols: %s\n", how);
}

@implementation UIImage (MacboxSymbols)
+ (BOOL)resolveClassMethod:(SEL)sel
{
	if (!gSymbolsEnsured && strncmp(sel_getName(sel), "systemImageNamed:", 17) == 0) {
		MBEnsureSymbols();
		return class_getInstanceMethod(object_getClass(self), sel) != NULL;
	}
	return [super resolveClassMethod:sel];
}
@end
