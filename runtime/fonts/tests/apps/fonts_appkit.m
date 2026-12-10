// fonts_appkit.m - AppKit test app for runtime/fonts: bundled fonts (ATSApplicationFontsPath),
// runtime registration (CTFontManagerRegisterFontsForURL, CTFontManagerRegisterGraphicsFont from
// CGFontCreateWithDataProvider), Apple font names and SF Symbols (NSImage).
// Build: mac-cc -I<runtime/fonts/shim> -framework AppKit -framework CoreText -framework CoreGraphics
// Bundle layout (tests/run-e2e.sh): Contents/Resources/Fonts/{Lobster-Regular,Lato-Regular,Lato-Bold}.ttf
//   (ATSApplicationFontsPath = Fonts), Contents/Resources/Runtime/{RobotoSlab-Bold,fa-solid-900}.ttf.
// Prints machine-readable lines: ROW <i> y=<top in view coords> h=<height> req=<name> fontName=...
// familyName=... file=<resolved file> ; REG ... ; SYMBOL ... ; FAMILIES ...
#import "macbox_fonts_decls.h"
#import <AppKit/AppKit.h>
#include <stdio.h>

#define W 940
#define H 700
#define ROWH 40

static NSArray *Rows(void)
{
	// name, sample text, size
	return @[
		@[ @"Lobster", @"Lobster: Handgloves 0123 Quick fox", @26 ],
		@[ @"Lobster-Regular", @"Lobster-Regular (PostScript name)", @26 ],
		@[ @"Lato-Bold", @"Lato-Bold: Handgloves 0123 Quick fox", @26 ],
		@[ @"Lato Bold", @"Lato Bold (full name)", @26 ],
		@[ @"RobotoSlab-Bold", @"RobotoSlab-Bold (registered by URL)", @26 ],
		@[ @"FontAwesome6Free-Solid", @"     (graphics font)", @26 ],
		@[ @"Helvetica", @"Helvetica: Handgloves 0123 Quick fox", @24 ],
		@[ @"HelveticaNeue-Bold", @"HelveticaNeue-Bold: Handgloves 0123", @24 ],
		@[ @"Times New Roman", @"Times New Roman: Handgloves 0123", @24 ],
		@[ @"Georgia", @"Georgia: Handgloves 0123 Quick fox", @24 ],
		@[ @"Menlo-Regular", @"Menlo-Regular: if (x != 0) { return; }", @22 ],
		@[ @"SF Mono", @"SF Mono: let x = [1, 2, 3]", @22 ],
		@[ @"Avenir-Heavy", @"Avenir-Heavy: Handgloves 0123", @24 ],
		@[ @"SFProText-Semibold", @"SFProText-Semibold: Settings", @24 ],
		@[ @"NoSuchFontMacbox", @"NoSuchFontMacbox (control: fallback)", @24 ],
	];
}

static NSArray *Symbols(void)
{
	return @[ @"heart.fill", @"star", @"gear", @"trash", @"chevron.right", @"magnifyingglass", @"person.crop.circle",
	          @"house.fill", @"xmark", @"checkmark.circle.fill", @"square.and.arrow.up", @"plus", @"bell.slash",
	          @"macbox.not.a.symbol" ];
}

typedef const char *(*ResolveFn)(const char *);

@interface FontsView : NSView
@end
@implementation FontsView
- (BOOL)isFlipped { return YES; }
- (void)drawRect:(NSRect)r
{
	[[NSColor whiteColor] set];
	NSRectFill([self bounds]);
	NSArray *rows = Rows();
	for (NSUInteger i = 0; i < [rows count]; i++) {
		NSArray *row = rows[i];
		NSFont *f = [NSFont fontWithName:row[0] size:[row[2] doubleValue]];
		if (!f) continue;
		[row[1] drawAtPoint:NSMakePoint(12, 8 + i * ROWH) withAttributes:@{ NSFontAttributeName : f, NSForegroundColorAttributeName : [NSColor blackColor] }];
	}
	NSArray *syms = Symbols();
	CGFloat y = 8 + [rows count] * ROWH + 10;
	for (NSUInteger i = 0; i < [syms count]; i++) {
		id img = nil;
		if ([NSImage respondsToSelector:@selector(imageWithSystemSymbolName:accessibilityDescription:)])
			img = [NSImage performSelector:@selector(imageWithSystemSymbolName:accessibilityDescription:) withObject:syms[i] withObject:nil];
		if (img) [(NSImage *)img drawInRect:NSMakeRect(12 + i * 62, y, 48, 48)];
	}
}
@end

@interface AppDelegate : NSObject <NSApplicationDelegate>
@property (strong) NSWindow *window;
@end
@implementation AppDelegate
- (void)applicationDidFinishLaunching:(NSNotification *)n
{
	NSString *res = [[NSBundle mainBundle] resourcePath];
	ResolveFn resolve0 = (ResolveFn)dlsym(MB_RTLD_DEFAULT, "MacboxResolveFontFile");
	// request BEFORE registration (size 27: its own NSFont cache key, the drawn row uses 26)
	NSFont *pre = [NSFont fontWithName:@"RobotoSlab-Bold" size:27];
	CGFloat wpre = [@"Handgloves" sizeWithAttributes:@{ NSFontAttributeName : pre }].width;
	NSURL *slab = [NSURL fileURLWithPath:[res stringByAppendingPathComponent:@"Runtime/RobotoSlab-Bold.ttf"]];
	CFErrorRef err = NULL;
	bool ok = CTFontManagerRegisterFontsForURL((CFURLRef)slab, kCTFontManagerScopeProcess, &err);
	printf("REG url ok=%d err=%ld\n", ok, err ? (long)[(NSError *)err code] : 0L);
	err = NULL;
	bool again = CTFontManagerRegisterFontsForURL((CFURLRef)slab, kCTFontManagerScopeProcess, &err);
	printf("REG url-again ok=%d err=%ld\n", again, err ? (long)[(NSError *)err code] : 0L);
	NSFont *post = [NSFont fontWithName:@"RobotoSlab-Bold" size:27];
	CGFloat wpost = [@"Handgloves" sizeWithAttributes:@{ NSFontAttributeName : post }].width;
	NSFont *fresh = [NSFont fontWithName:@"RobotoSlab-Bold" size:27.5];
	CGFloat wfresh = [@"Handgloves" sizeWithAttributes:@{ NSFontAttributeName : fresh }].width * 27 / 27.5;
	printf("CACHE before-register width=%.1f after-register same-object=%d width=%.1f new-size width(scaled)=%.1f file=%s\n", wpre, pre == post, wpost, wfresh,
	       resolve0 ? resolve0("RobotoSlab-Bold") : "-");
	typedef bool (*UnregFn)(CFURLRef, CTFontManagerScope, CFErrorRef *);
	UnregFn unreg = (UnregFn)dlsym(MB_RTLD_DEFAULT, "MacboxCTFontManagerUnregisterFontsForURL");
	if (unreg) {
		bool u = unreg((CFURLRef)slab, kCTFontManagerScopeProcess, NULL);
		printf("UNREG ok=%d file-after=%s\n", u, resolve0 ? resolve0("RobotoSlab-Bold") : "-");
		bool r = CTFontManagerRegisterFontsForURL((CFURLRef)slab, kCTFontManagerScopeProcess, NULL);
		printf("REREG ok=%d file-after=%s lobster-still=%s\n", r, resolve0 ? resolve0("RobotoSlab-Bold") : "-", resolve0 ? resolve0("Lobster") : "-");
	}
	// runtime registration of a graphics font made from data
	NSData *fa = [NSData dataWithContentsOfFile:[res stringByAppendingPathComponent:@"Runtime/fa-solid-900.ttf"]];
	CGDataProviderRef prov = CGDataProviderCreateWithCFData((CFDataRef)fa);
	CGFontRef cg = CGFontCreateWithDataProvider(prov);
	err = NULL;
	bool gok = cg ? CTFontManagerRegisterGraphicsFont(cg, &err) : false;
	printf("REG graphics cgfont=%d ok=%d err=%ld\n", cg != NULL, gok, err ? (long)[(NSError *)err code] : 0L);
	NSArray *fams = (NSArray *)CTFontManagerCopyAvailableFontFamilyNames();
	printf("FAMILIES count=%lu Lobster=%d Lato=%d RobotoSlab=%d FontAwesome=%d\n", (unsigned long)[fams count],
	       [fams containsObject:@"Lobster"], [fams containsObject:@"Lato"], [fams containsObject:@"Roboto Slab"],
	       [fams containsObject:@"Font Awesome 6 Free"]);

	ResolveFn resolve = (ResolveFn)dlsym(MB_RTLD_DEFAULT, "MacboxResolveFontFile");
	NSArray *rows = Rows();
	for (NSUInteger i = 0; i < [rows count]; i++) {
		NSArray *row = rows[i];
		NSFont *f = [NSFont fontWithName:row[0] size:[row[2] doubleValue]];
		const char *file = resolve ? resolve([row[0] UTF8String]) : NULL;
		NSSize sz = f ? [row[1] sizeWithAttributes:@{ NSFontAttributeName : f }] : NSZeroSize;
		printf("ROW %lu y=%d h=%d req=%s nonnil=%d fontName=%s familyName=%s file=%s width=%.1f\n", (unsigned long)i, 8 + (int)i * ROWH, ROWH,
		       [row[0] UTF8String], f != nil, [[f fontName] UTF8String], [[f familyName] UTF8String], file ?: "-", sz.width);
	}
	for (NSString *s in Symbols()) {
		id img = [NSImage respondsToSelector:@selector(imageWithSystemSymbolName:accessibilityDescription:)]
		             ? [NSImage performSelector:@selector(imageWithSystemSymbolName:accessibilityDescription:) withObject:s withObject:nil] : nil;
		printf("SYMBOL %s image=%d size=%.0fx%.0f\n", [s UTF8String], img != nil, img ? [img size].width : 0, img ? [img size].height : 0);
	}
	self.window = [[NSWindow alloc] initWithContentRect:NSMakeRect(20, 40, W, H) styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];
	[self.window setTitle:@"macbox fonts appkit"];
	[self.window setContentView:[[FontsView alloc] initWithFrame:NSMakeRect(0, 0, W, H)]];
	[self.window makeKeyAndOrderFront:nil];
	printf("CONTENT %dx%d\nREADY\n", W, H);
}
@end

int main(int argc, char **argv)
{
	setbuf(stdout, NULL);
	@autoreleasepool {
		NSApplication *app = [NSApplication sharedApplication];
		AppDelegate *d = [[AppDelegate alloc] init];
		[app setDelegate:d];
		[app run];
	}
	return 0;
}
