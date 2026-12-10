// symbols_gallery.m - draws SF Symbol names through the macbox fallback (NSImage
// +imageWithSystemSymbolName:) for a visual check: the first 120 names of symbols/common-names.txt,
// the 9 weights, the 3 scales, outline vs fill, and a tinted (hierarchical colour) image.
// Build: mac-cc -I<runtime/fonts/shim> -framework AppKit -o symbols_gallery symbols_gallery.m
// Run with DYLD_INSERT_LIBRARIES=<libmacbox-fonts.dylib>; arg 1 = path of common-names.txt (Linux path ok).
#import "macbox_fonts_decls.h"
#import <AppKit/AppKit.h>
#include <stdio.h>

static NSArray *gNames;
static id Sym(NSString *name, id cfg)
{
	id img = [NSImage performSelector:@selector(imageWithSystemSymbolName:accessibilityDescription:) withObject:name withObject:nil];
	return cfg ? [img performSelector:@selector(imageWithSymbolConfiguration:) withObject:cfg] : img;
}
static id Cfg(CGFloat pt, CGFloat weight, long scale)
{
	Class c = NSClassFromString(@"NSImageSymbolConfiguration");
	return ((id (*)(id, SEL, CGFloat, CGFloat, long))objc_msgSend)(c, @selector(configurationWithPointSize:weight:scale:), pt, weight, scale);
}

@interface GalleryView : NSView
@end
@implementation GalleryView
- (BOOL)isFlipped { return YES; }
- (void)label:(NSString *)s at:(NSPoint)p size:(CGFloat)sz
{
	[s drawAtPoint:p withAttributes:@{ NSFontAttributeName : [NSFont systemFontOfSize:sz], NSForegroundColorAttributeName : [NSColor darkGrayColor] }];
}
- (void)drawRect:(NSRect)r
{
	[[NSColor whiteColor] set];
	NSRectFill([self bounds]);
	if (![NSImage respondsToSelector:@selector(imageWithSystemSymbolName:accessibilityDescription:)]) {
		[self label:@"no +imageWithSystemSymbolName: (shim not loaded)" at:NSMakePoint(10, 10) size:16];
		return;
	}
	id cfg = Cfg(20, 0, 2);
	for (NSUInteger i = 0; i < [gNames count] && i < 120; i++) {
		CGFloat x = 8 + (i % 12) * 76, y = 8 + (i / 12) * 50;
		id img = Sym(gNames[i], cfg);
		NSSize s = [img size];
		[img drawInRect:NSMakeRect(x + (76 - s.width) / 2, y, s.width, s.height)];
		NSString *n = gNames[i];
		if ([n length] > 13) n = [[n substringToIndex:12] stringByAppendingString:@"…"];
		[self label:n at:NSMakePoint(x + 2, y + 28) size:9];
	}
	CGFloat y = 8 + 10 * 50 + 6;
	CGFloat weights[9] = { -0.8, -0.6, -0.4, 0, 0.23, 0.3, 0.4, 0.56, 0.62 };
	NSArray *wn = @[ @"ultraLight", @"thin", @"light", @"regular", @"medium", @"semibold", @"bold", @"heavy", @"black" ];
	[self label:@"weights:" at:NSMakePoint(8, y + 8) size:11];
	for (int i = 0; i < 9; i++) {
		id img = Sym(@"star", Cfg(24, weights[i], 2));
		[img drawInRect:NSMakeRect(80 + i * 76, y, [img size].width, [img size].height)];
		[self label:wn[i] at:NSMakePoint(80 + i * 76, y + 32) size:9];
	}
	y += 56;
	[self label:@"scales:" at:NSMakePoint(8, y + 8) size:11];
	NSArray *sn = @[ @"small", @"medium", @"large" ];
	for (int i = 0; i < 3; i++) {
		id img = Sym(@"magnifyingglass", Cfg(24, 0, i + 1));
		[img drawInRect:NSMakeRect(80 + i * 76, y, [img size].width, [img size].height)];
		[self label:sn[i] at:NSMakePoint(80 + i * 76, y + 34) size:9];
	}
	[self label:@"outline / fill:" at:NSMakePoint(330, y + 8) size:11];
	NSArray *pairs = @[ @"heart", @"heart.fill", @"bell", @"bell.fill", @"house", @"house.fill", @"star", @"star.fill" ];
	for (NSUInteger i = 0; i < [pairs count]; i++) {
		id img = Sym(pairs[i], Cfg(24, 0, 2));
		[img drawInRect:NSMakeRect(430 + i * 52, y, [img size].width, [img size].height)];
	}
	y += 56;
	[self label:@"hierarchical colour (monochrome tint fallback):" at:NSMakePoint(8, y + 8) size:11];
	Class c = NSClassFromString(@"NSImageSymbolConfiguration");
	NSArray *cols = @[ [NSColor redColor], [NSColor blueColor], [NSColor colorWithCalibratedRed:0 green:0.6 blue:0.2 alpha:1] ];
	NSArray *cn = @[ @"heart.fill", @"cloud.rain", @"leaf.fill" ];
	for (int i = 0; i < 3; i++) {
		id tint = [c performSelector:@selector(configurationWithHierarchicalColor:) withObject:cols[i]];
		id cfg2 = [Cfg(24, 0, 2) performSelector:@selector(configurationByApplyingConfiguration:) withObject:tint];
		id img = Sym(cn[i], cfg2);
		[img drawInRect:NSMakeRect(330 + i * 52, y, [img size].width, [img size].height)];
	}
	[self label:@"unmapped:" at:NSMakePoint(520, y + 8) size:11];
	id ph = Sym(@"macbox.unmapped.example", Cfg(24, 0, 2));
	[ph drawInRect:NSMakeRect(600, y, [ph size].width, [ph size].height)];
}
@end

@interface GDelegate : NSObject <NSApplicationDelegate>
@property (strong) NSWindow *window;
@end
@implementation GDelegate
- (void)applicationDidFinishLaunching:(NSNotification *)n
{
	self.window = [[NSWindow alloc] initWithContentRect:NSMakeRect(10, 10, 930, 700) styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];
	[self.window setTitle:@"macbox symbols gallery"];
	[self.window setContentView:[[GalleryView alloc] initWithFrame:NSMakeRect(0, 0, 930, 700)]];
	[self.window makeKeyAndOrderFront:nil];
	printf("GALLERY names=%lu\n", (unsigned long)[gNames count]);
}
@end

int main(int argc, char **argv)
{
	setbuf(stdout, NULL);
	@autoreleasepool {
		NSString *path = argc > 1 ? [NSString stringWithUTF8String:argv[1]] : @"common-names.txt";
		if (![path hasPrefix:@"/Volumes/"] && [path hasPrefix:@"/"]) path = [@"/Volumes/SystemRoot" stringByAppendingString:path];
		NSMutableArray *names = [NSMutableArray array];
		for (NSString *l in [[NSString stringWithContentsOfFile:path encoding:NSUTF8StringEncoding error:NULL] componentsSeparatedByString:@"\n"])
			if ([l length] && ![l hasPrefix:@"#"]) [names addObject:l];
		gNames = names;
		NSApplication *app = [NSApplication sharedApplication];
		GDelegate *d = [[GDelegate alloc] init];
		[app setDelegate:d];
		[app run];
	}
	return 0;
}
