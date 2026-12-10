// fonts_uikit.m - UIKit test app for runtime/fonts: UIAppFonts, runtime registration, UIFont
// family queries, Apple font names and SF Symbols (UIImage systemImageNamed:).
// Build: runtime/uikit/build-app.sh --bundle dev.macbox.fontsuikit -o FontsUIKit fonts_uikit.m
//        (Darling's SDK headers); tests/run-e2e.sh adds UIAppFonts + the font files to the bundle.
// Prints: UIROW <i> y=.. req=.. fontName=.. familyName=.. nsFont=.. ; UIFAMILIES ..; UISYMBOL ..
#import <UIKit/UIKit.h>
#import <AppKit/NSGraphicsContext.h>
#import <CoreText/CoreText.h>
#include <stdio.h>

#define ROWH 40

static NSArray *Rows(void)
{
	return @[
		@[ @"Lobster", @"Lobster (UIAppFonts): Handgloves 0123" ],
		@[ @"Lato-Bold", @"Lato-Bold (UIAppFonts): Handgloves" ],
		@[ @"RobotoSlab-Bold", @"RobotoSlab-Bold (registered by URL)" ],
		@[ @"HelveticaNeue-Medium", @"HelveticaNeue-Medium: Settings" ],
		@[ @"Menlo-Regular", @"Menlo-Regular: let x = 42" ],
		@[ @"Georgia-Bold", @"Georgia-Bold: Handgloves" ],
		@[ @"NoSuchFontMacbox", @"NoSuchFontMacbox (control)" ],
	];
}
static NSArray *Symbols(void)
{
	return @[ @"heart.fill", @"star.fill", @"gearshape", @"trash", @"chevron.right", @"magnifyingglass", @"person.crop.circle",
	          @"house", @"xmark.circle.fill", @"checkmark", @"square.and.arrow.up", @"plus.circle", @"macbox.not.a.symbol" ];
}

@interface SymbolsView : UIView
@property (strong) NSArray *images;
@end
@implementation SymbolsView
- (void)drawRect:(NSRect)rect
{
	CGContextRef c = (CGContextRef)[[NSGraphicsContext currentContext] graphicsPort];
	for (NSUInteger i = 0; i < [self.images count]; i++) {
		UIImage *img = self.images[i];
		CGImageRef cg = [img CGImage];
		CGRect r = CGRectMake(4 + i * 40, 4, 32, 32);
		CGContextSaveGState(c);   // the view is flipped (UIKit origin top-left): undo it for the image
		CGContextTranslateCTM(c, r.origin.x, r.origin.y + r.size.height);
		CGContextScaleCTM(c, 1, -1);
		CGContextDrawImage(c, CGRectMake(0, 0, r.size.width, r.size.height), cg);
		CGContextRestoreGState(c);
	}
}
@end

@interface FontsDelegate : UIResponder <UIApplicationDelegate>
@property (nonatomic, strong) UIWindow *window;
@end
@implementation FontsDelegate
- (BOOL)application:(UIApplication *)app didFinishLaunchingWithOptions:(NSDictionary *)opts
{
	NSString *res = [[NSBundle mainBundle] resourcePath];
	CFErrorRef err = NULL;
	NSURL *slab = [NSURL fileURLWithPath:[res stringByAppendingPathComponent:@"Runtime/RobotoSlab-Bold.ttf"]];
	bool ok = CTFontManagerRegisterFontsForURL((__bridge CFURLRef)slab, 1 /* kCTFontManagerScopeProcess: not in Darling's header */, &err);
	printf("UIREG url ok=%d\n", ok);
	NSArray *fams = [UIFont respondsToSelector:@selector(familyNames)] ? [UIFont performSelector:@selector(familyNames)] : nil;
	NSArray *lob = [UIFont respondsToSelector:@selector(fontNamesForFamilyName:)] ? [UIFont performSelector:@selector(fontNamesForFamilyName:) withObject:@"Lato"] : nil;
	printf("UIFAMILIES count=%lu Lobster=%d Lato=%d RobotoSlab=%d LatoFaces=%s\n", (unsigned long)[fams count], [fams containsObject:@"Lobster"],
	       [fams containsObject:@"Lato"], [fams containsObject:@"Roboto Slab"], [[lob componentsJoinedByString:@","] UTF8String] ?: "-");

	UIWindow *w = [[UIWindow alloc] initWithFrame:CGRectMake(0, 0, 640, 420)];
	w.backgroundColor = [UIColor whiteColor];
	UIViewController *vc = [[UIViewController alloc] init];
	UIView *v = vc.view;
	NSArray *rows = Rows();
	for (NSUInteger i = 0; i < [rows count]; i++) {
		UIFont *f = [UIFont fontWithName:rows[i][0] size:24];
		UILabel *l = [[UILabel alloc] initWithFrame:CGRectMake(12, 8 + i * ROWH, 620, ROWH)];
		l.text = rows[i][1]; l.font = f; l.textColor = [UIColor blackColor];
		[v addSubview:l];
		id ns = [f respondsToSelector:@selector(nsFont)] ? [f performSelector:@selector(nsFont)] : nil;
		NSString *fam = [f respondsToSelector:@selector(familyName)] ? [f performSelector:@selector(familyName)] : @"(no -familyName)";
		printf("UIROW %lu y=%d req=%s nonnil=%d fontName=%s familyName=%s nsFont=%s\n", (unsigned long)i, 8 + (int)i * ROWH, [rows[i][0] UTF8String],
		       f != nil, [[f fontName] UTF8String], [fam UTF8String], [[ns fontName] UTF8String] ?: "-");
	}
	NSMutableArray *imgs = [NSMutableArray array];
	for (NSString *s in Symbols()) {
		UIImage *img = [UIImage respondsToSelector:@selector(systemImageNamed:)] ? [UIImage performSelector:@selector(systemImageNamed:) withObject:s] : nil;
		printf("UISYMBOL %s image=%d size=%.0fx%.0f\n", [s UTF8String], img != nil, img.size.width, img.size.height);
		if (img) [imgs addObject:img];
	}
	// a configured one: bold, large, red tint
	Class cfgc = NSClassFromString(@"UIImageSymbolConfiguration");
	id cfg = [cfgc respondsToSelector:@selector(configurationWithPointSize:weight:scale:)]
	             ? ((id (*)(id, SEL, CGFloat, long, long))objc_msgSend)(cfgc, @selector(configurationWithPointSize:weight:scale:), 28.0, 7L, 3L) : nil;
	UIImage *big = cfg ? ((id (*)(id, SEL, id, id))objc_msgSend)([UIImage class], @selector(systemImageNamed:withConfiguration:), @"bell.fill", cfg) : nil;
	UIImage *red = [big respondsToSelector:@selector(imageWithTintColor:)] ? [big performSelector:@selector(imageWithTintColor:) withObject:[UIColor redColor]] : nil;
	printf("UISYMBOL bell.fill+cfg(28,bold,large)+red image=%d size=%.0fx%.0f\n", red != nil, red.size.width, red.size.height);
	if (red) [imgs addObject:red];
	SymbolsView *sv = [[SymbolsView alloc] initWithFrame:CGRectMake(12, 8 + [rows count] * ROWH + 8, 620, 44)];
	sv.images = imgs;
	[v addSubview:sv];
	w.rootViewController = vc; self.window = w; [w makeKeyAndVisible];
	printf("UIREADY\n");
	return YES;
}
@end
int main(int argc, char *argv[]) { setbuf(stdout, NULL); return UIApplicationMain(argc, argv, nil, @"FontsDelegate"); }
