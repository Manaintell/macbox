// MacboxUIKitFonts.m - compiled INTO UIKit.framework by runtime/uikit/build-uikit.sh.
//
// Bold system font. Darling's AppKit (Cocotron, June 2026 debs) implements
// +[NSFont boldSystemFontOfSize:] as convertFont:toHaveTrait:NSBoldFontMask on the system font,
// whose fontName is the bare family name "San Francisco". NSFontManager looks that name up as a
// *typeface* name (the fontconfig pattern string of one face), finds none, logs
// "convertFont:toHaveTrait: failed, San Francisco 2" and returns the regular font - so every bold
// UIKit label or button title renders regular, whatever fonts are installed.
//
// With runtime/uikit/fonts installed, fontconfig resolves the family "San Francisco" to Inter
// (SIL OFL). This swizzle makes +boldSystemFontOfSize: pick the face whose style is "Bold" from
// the family AppKit itself resolves for "San Francisco" (NSFontFamily, the same lookup
// NSFontManager uses), and falls back to the original implementation when there is no such face
// (for example when the fonts are not installed). Set MACBOX_UIKIT_NO_BOLD_FIX=1 to disable.
#import <AppKit/NSFont.h>
#import <AppKit/NSFontManager.h>
#import <Foundation/Foundation.h>
#import <objc/runtime.h>
#import <objc/message.h>
#include <stdlib.h>
#include <stdio.h>

static IMP sOriginalBold;

static NSFont *MacboxBoldSystemFont(id self, SEL _cmd, CGFloat size)
{
	Class familyClass = NSClassFromString(@"NSFontFamily");
	NSFont *regular = [NSFont systemFontOfSize:size];
	// The system font's fontName is the family name AppKit asks fontconfig for ("San Francisco").
	// (-familyName of that font is not reliable on the June AppKit: it named DejaVu Sans.)
	NSString *familyName = [regular fontName];
	id family = nil;
	if (familyClass != Nil && familyName != nil && [familyClass respondsToSelector:@selector(fontFamilyWithName:)])
		family = ((id (*)(id, SEL, id))objc_msgSend)(familyClass, @selector(fontFamilyWithName:), familyName);
	NSArray *faces = [family respondsToSelector:@selector(typefaces)] ? [family performSelector:@selector(typefaces)] : nil;
	NSString *best = nil;
	for (id face in faces) {
		NSString *style = [face respondsToSelector:@selector(traitName)] ? [face performSelector:@selector(traitName)] : nil;
		if ([style caseInsensitiveCompare:@"Bold"] == NSOrderedSame) { best = [face performSelector:@selector(name)]; break; }
	}
	if (getenv("MACBOX_UIKIT_TRACE_FONTS"))
		fprintf(stderr, "[uikit-fonts] bold system font: family %s, %lu faces, bold face %s\n", [familyName UTF8String],
		        (unsigned long)[faces count], best ? [best UTF8String] : "(none)");
	if (best != nil) {
		NSFont *bold = [NSFont fontWithName:best size:size];
		if (bold != nil) return bold;
	}
	return ((NSFont * (*)(id, SEL, CGFloat))sOriginalBold)(self, _cmd, size);
}

@interface MacboxBoldSystemFontFix : NSObject
@end
@implementation MacboxBoldSystemFontFix
+ (void)load
{
	if (getenv("MACBOX_UIKIT_NO_BOLD_FIX")) return;
	Method m = class_getClassMethod([NSFont class], @selector(boldSystemFontOfSize:));
	if (m == NULL) return;
	sOriginalBold = method_setImplementation(m, (IMP)MacboxBoldSystemFont);
}
@end
