// measure_darling.m - measure the same strings as measure_mac.m through Darling's AppKit
// (Cocotron NSFont + -[NSString sizeWithAttributes:]), requesting fonts by the names apps use.
// Build: mac-cc -I../shim -framework AppKit -o measure_darling measure_darling.m
// Run:   darling shell /Volumes/SystemRoot/<abs>/measure_darling > darling-metrics.json
//        (with DYLD_INSERT_LIBRARIES=<libmacbox-fonts.dylib> for the "after" numbers)
// SPDX-License-Identifier: MIT OR Apache-2.0
#import "macbox_fonts_decls.h"
#import <AppKit/AppKit.h>
#include <stdio.h>

typedef const char *(*ResolveFn)(const char *);

static NSArray *Strings(void)
{
	return @[ @"The quick brown fox jumps over the lazy dog.", @"Settings General Privacy Notifications",
	          @"0123456789 $1,234.56 (42%)", @"Hello, World! Wi-Fi & Bluetooth", @"你好世界，中文排版测试。",
	          @"こんにちは、日本語のテキスト", @"😀👍🎉🚀",
	          @"\u2600\u2602\u260E\u2708\u2709\u2764" /* BMP symbols: emoji fonts, no surrogate pairs */ ];
}

static NSDictionary *Measure(NSString *label, NSString *req, NSFont *f)
{
	static ResolveFn resolve;
	if (!resolve) resolve = (ResolveFn)dlsym(MB_RTLD_DEFAULT, "MacboxResolveFontFile");
	NSMutableArray *w = [NSMutableArray array];
	for (NSString *s in Strings()) [w addObject:@([s sizeWithAttributes:@{ NSFontAttributeName : f }].width)];
	const char *file = resolve ? resolve([[f fontName] UTF8String]) : NULL;
	#define NUM(x) ((x) == (x) ? (id)@(x) : (id)[NSNull null])   /* NaN (bitmap-only fonts) -> null */
	return @{ @"label" : label, @"requested" : req, @"fontName" : [f fontName] ?: @"", @"familyName" : [f familyName] ?: @"",
	          @"file" : file ? @(file) : @"", @"size" : @([f pointSize]), @"ascent" : NUM([f ascender]), @"descent" : NUM(-[f descender]),
	          @"leading" : NUM([f leading]), @"line_width" : w };
}

int main(int argc, char **argv)
{
	@autoreleasepool {
		const CGFloat S = 40;
		NSMutableDictionary *apple = [NSMutableDictionary dictionary], *cand = [NSMutableDictionary dictionary];
		NSDictionary *named = @{ @"Helvetica" : @"Helvetica", @"Helvetica Neue" : @"HelveticaNeue", @"Arial" : @"ArialMT",
		                         @"Times New Roman" : @"TimesNewRomanPSMT", @"Times" : @"Times-Roman", @"Georgia" : @"Georgia",
		                         @"Courier New" : @"CourierNewPSMT", @"Courier" : @"Courier", @"Menlo" : @"Menlo-Regular", @"Monaco" : @"Monaco",
		                         @"Avenir" : @"Avenir-Book", @"Avenir Next" : @"AvenirNext-Regular", @"PingFang SC" : @"PingFangSC-Regular",
		                         @"Hiragino Sans" : @"HiraginoSans-W3", @"Apple Color Emoji" : @"AppleColorEmoji", @"Lucida Grande" : @"LucidaGrande",
		                         @"SF Mono" : @"SFMono-Regular", @"SF Pro Rounded" : @"SFProRounded-Regular", @"New York" : @"NewYork-Regular",
		                         @"SF Pro" : @"SFProDisplay-Regular" };
		for (NSString *k in named) apple[k] = Measure(k, named[k], [NSFont fontWithName:named[k] size:S]);
		apple[@"SF Pro (17pt)"] = Measure(@"SF Pro (17pt)", @"+systemFontOfSize:17", [NSFont systemFontOfSize:17]);
		apple[@"SF Pro (system 40pt)"] = Measure(@"SF Pro (system 40pt)", @"+systemFontOfSize:40", [NSFont systemFontOfSize:S]);
		for (NSString *fam in @[ @"Inter", @"Inter Display", @"Liberation Sans", @"Liberation Serif", @"Liberation Mono", @"Gelasio", @"Nunito Sans",
		                         @"Nunito", @"JetBrains Mono", @"DejaVu Sans Mono", @"DejaVu Sans", @"Nimbus Sans", @"Noto Sans CJK SC", @"Noto Emoji", @"Noto Color Emoji" ])
			cand[fam] = Measure(fam, fam, [NSFont fontWithName:fam size:S]);
		NSDictionary *out = @{ @"apple" : apple, @"candidates" : cand, @"strings" : Strings(), @"engine" : @"Darling Cocotron AppKit (NSString sizeWithAttributes:)" };
		NSData *j = [NSJSONSerialization dataWithJSONObject:out options:NSJSONWritingPrettyPrinted error:NULL];
		fwrite([j bytes], 1, [j length], stdout);
		printf("\n");
	}
	return 0;
}
