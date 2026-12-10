// measure_mac.m - measure text widths and line heights with the REAL Apple fonts on a Mac
// (CoreText, offscreen, no window, no screen capture), plus open candidate fonts loaded from files
// (same engine -> font-intrinsic deltas). Writes JSON with numbers only; no font data leaves the Mac.
//   clang -fobjc-arc -framework Foundation -framework CoreText -framework AppKit measure_mac.m -o measure_mac
//   ./measure_mac <candidate-font-dir> > mac-metrics.json
// SPDX-License-Identifier: MIT OR Apache-2.0
#import <Foundation/Foundation.h>
#import <AppKit/AppKit.h>
#import <CoreText/CoreText.h>

static NSArray *Strings(void)
{
	return @[ @"The quick brown fox jumps over the lazy dog.", @"Settings General Privacy Notifications",
	          @"0123456789 $1,234.56 (42%)", @"Hello, World! Wi-Fi & Bluetooth", @"你好世界，中文排版测试。",
	          @"こんにちは、日本語のテキスト", @"😀👍🎉🚀",
	          @"\u2600\u2602\u260E\u2708\u2709\u2764" /* BMP symbols: emoji fonts, no surrogate pairs */ ];
}

static NSDictionary *Measure(CTFontRef f)
{
	NSMutableArray *w = [NSMutableArray array], *adv = [NSMutableArray array];
	for (NSString *s in Strings()) {
		NSAttributedString *as = [[NSAttributedString alloc] initWithString:s attributes:@{ (id)kCTFontAttributeName : (__bridge id)f }];
		CTLineRef line = CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)as);
		double width = CTLineGetTypographicBounds(line, NULL, NULL, NULL);
		CFRelease(line);
		// advance sum of the font's own glyphs (no kerning, no fallback): font-intrinsic width
		NSUInteger n = [s length];
		UniChar *u = malloc(n * sizeof(UniChar)); CGGlyph *g = malloc(n * sizeof(CGGlyph)); CGSize *a = malloc(n * sizeof(CGSize));
		[s getCharacters:u range:NSMakeRange(0, n)];
		bool all = CTFontGetGlyphsForCharacters(f, u, g, (CFIndex)n);
		double sum = CTFontGetAdvancesForGlyphs(f, kCTFontOrientationHorizontal, g, a, (CFIndex)n);
		free(u); free(g); free(a);
		[w addObject:@(width)];
		[adv addObject:all ? @(sum) : [NSNull null]];
	}
	return @{ @"ps" : (__bridge_transfer NSString *)CTFontCopyPostScriptName(f), @"family" : (__bridge_transfer NSString *)CTFontCopyFamilyName(f),
	          @"size" : @(CTFontGetSize(f)), @"ascent" : @(CTFontGetAscent(f)), @"descent" : @(CTFontGetDescent(f)),
	          @"leading" : @(CTFontGetLeading(f)), @"line_width" : w, @"advance_sum" : adv };
}

int main(int argc, char **argv)
{
	@autoreleasepool {
		const CGFloat S = 40;
		NSMutableDictionary *out = [NSMutableDictionary dictionary];
		NSMutableDictionary *apple = [NSMutableDictionary dictionary];
		// name -> PostScript name to request (verified against what CoreText returns)
		NSDictionary *named = @{ @"Helvetica" : @"Helvetica", @"Helvetica Neue" : @"HelveticaNeue", @"Arial" : @"ArialMT",
		                         @"Times New Roman" : @"TimesNewRomanPSMT", @"Times" : @"Times-Roman", @"Georgia" : @"Georgia",
		                         @"Courier New" : @"CourierNewPSMT", @"Courier" : @"Courier", @"Menlo" : @"Menlo-Regular", @"Monaco" : @"Monaco",
		                         @"Avenir" : @"Avenir-Book", @"Avenir Next" : @"AvenirNext-Regular", @"PingFang SC" : @"PingFangSC-Regular",
		                         @"Hiragino Sans" : @"HiraginoSans-W3", @"Apple Color Emoji" : @"AppleColorEmoji", @"Lucida Grande" : @"LucidaGrande" };
		for (NSString *k in named) {
			CTFontRef f = CTFontCreateWithName((__bridge CFStringRef)named[k], S, NULL);
			NSMutableDictionary *m = [Measure(f) mutableCopy];
			m[@"requested"] = named[k];
			m[@"available"] = @([m[@"ps"] isEqual:named[k]]);   // CoreText silently substitutes missing names
			apple[k] = m;
			CFRelease(f);
		}
		// system designs: only reachable through the system-font APIs
		NSFont *sys = [NSFont systemFontOfSize:S], *sys17 = [NSFont systemFontOfSize:17], *mono = [NSFont monospacedSystemFontOfSize:S weight:NSFontWeightRegular];
		NSFontDescriptor *rd = [[sys fontDescriptor] fontDescriptorWithDesign:NSFontDescriptorSystemDesignRounded];
		NSFontDescriptor *sd = [[sys fontDescriptor] fontDescriptorWithDesign:NSFontDescriptorSystemDesignSerif];
		NSDictionary *sysfonts = @{ @"SF Pro" : sys, @"SF Pro (17pt)" : sys17, @"SF Mono" : mono,
		                            @"SF Pro Rounded" : rd ? [NSFont fontWithDescriptor:rd size:S] : [NSNull null],
		                            @"New York" : sd ? [NSFont fontWithDescriptor:sd size:S] : [NSNull null] };
		for (NSString *k in sysfonts) {
			if (sysfonts[k] == [NSNull null]) continue;
			NSMutableDictionary *m = [Measure((__bridge CTFontRef)sysfonts[k]) mutableCopy];
			m[@"requested"] = @"system design API"; m[@"available"] = @YES;
			apple[k] = m;
		}
		out[@"apple"] = apple;
		// candidates from files (open fonts), same engine
		NSMutableDictionary *cand = [NSMutableDictionary dictionary];
		if (argc > 1) {
			NSString *dir = [NSString stringWithUTF8String:argv[1]];
			for (NSString *f in [[NSFileManager defaultManager] contentsOfDirectoryAtPath:dir error:NULL]) {
				if (!([f hasSuffix:@".ttf"] || [f hasSuffix:@".otf"])) continue;
				NSURL *u = [NSURL fileURLWithPath:[dir stringByAppendingPathComponent:f]];
				NSArray *ds = (__bridge_transfer NSArray *)CTFontManagerCreateFontDescriptorsFromURL((__bridge CFURLRef)u);
				if (![ds count]) continue;
				CTFontRef font = CTFontCreateWithFontDescriptor((__bridge CTFontDescriptorRef)ds[0], S, NULL);
				NSMutableDictionary *m = [Measure(font) mutableCopy];
				m[@"file"] = f;
				cand[m[@"ps"]] = m;
				CFRelease(font);
			}
		}
		out[@"candidates"] = cand;
		out[@"strings"] = Strings();
		out[@"engine"] = @"CoreText (macOS), offscreen";
		out[@"os"] = [[NSProcessInfo processInfo] operatingSystemVersionString];
		NSData *j = [NSJSONSerialization dataWithJSONObject:out options:NSJSONWritingPrettyPrinted | NSJSONWritingSortedKeys error:NULL];
		fwrite([j bytes], 1, [j length], stdout);
	}
	return 0;
}
