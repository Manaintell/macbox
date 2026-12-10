// MacboxFonts.m - libmacbox-fonts.dylib: app fonts, Apple font names and SF Symbols fallback for
// apps running under Darling (Cocotron AppKit + Darling UIKit). Clean-room; built with
// runtime/scripts/mac-cc (see build-shim.sh). Load it with DYLD_INSERT_LIBRARIES (Darling path) or
// compile it into a framework (see ../INTEGRATION.md).
// SPDX-License-Identifier: MIT OR Apache-2.0
//
// Why each piece exists (sources: darlinghq/darling-cocotron c8d38d16, the commit Darling
// v0.1.20260608 pins; darlinghq/darling 0f49f030 for UIKit):
//  * CoreText/CTFontManager.m: CTFontManagerRegisterFontsForURL, RegisterGraphicsFont,
//    UnregisterGraphicsFont and CopyAvailableFontFamilyNames are printf("STUB ...") stubs that
//    return false/nil. CoreGraphics' CGFontCreateWithDataProvider is a stub too (measured in E2B).
//    -> replaced here through dyld __interpose.
//  * Onyx2D/O2Font_freetype.m: every font lookup (NSFont, CTFont, CGFontCreateWithFontName) goes
//    through +[O2Font_freetype filenameForPattern:], which hands the *name* to FcNameParse on one
//    private FcConfig (O2FontSharedFontConfig(), FcInitLoadConfigAndFonts). FcNameParse treats
//    "-..." as a size, so PostScript names lose their style ("Lato-Bold" -> family "Lato", any
//    face) and names without spaces miss ("RobotoSlab-Bold" -> "RobotoSlab" -> DejaVu Sans).
//    FcFontMatch never fails, so NSFont fontWithName: is never nil. -> the lookup is swizzled to
//    resolve PostScript and full names exactly first, then Apple PostScript names via a table.
//  * The same file adds ATSApplicationFontsPath with FcConfigAppFontAddDir/File, but passes the
//    Darling path (/Volumes/SystemRoot/... or a prefix path); the native (Linux) libfontconfig
//    resolves paths in the Linux namespace, so the add fails (returns 0, measured). UIAppFonts is
//    not read at all. -> registered here with Linux paths (files outside /Volumes/SystemRoot are
//    copied to /tmp/macbox-fonts-<uid>/ first).
//  * Darling UIKit's UIFont has no -familyName/+familyNames/+fontNamesForFamilyName:, and UIImage
//    has no +systemImageNamed:. AppKit has no +imageWithSystemSymbolName:. -> added when missing.
//
// Environment: MACBOX_FONTS_HOME   Linux dir with icons/ and symbols/ (default /usr/local/share/macbox-fonts)
//              MACBOX_FONTS_TRACE=1  log decisions to stderr     MACBOX_FONTS_DISABLE=1  do nothing
//              MACBOX_SYMBOLS_DISABLE=1  no SF Symbols methods
#import "macbox_fonts_decls.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#define SYSROOT @"/Volumes/SystemRoot"
static int gTrace;
#define TRACE(...) do { if (gTrace) { fprintf(stderr, "[macbox-fonts] " __VA_ARGS__); fputc('\n', stderr); } } while (0)

// ---------------------------------------------------------------- fontconfig (native) access
typedef void FcConfig; typedef void FcPattern; typedef void FcObjectSet;
typedef struct { int nfont; int sfont; FcPattern **fonts; } FcFontSet;
static struct {
	FcConfig *(*shared)(void);
	int (*addFile)(FcConfig *, const char *);
	int (*addDir)(FcConfig *, const char *);
	void (*clear)(FcConfig *);
	FcPattern *(*patCreate)(void);
	void (*patDestroy)(FcPattern *);
	FcObjectSet *(*osCreate)(void);
	int (*osAdd)(FcObjectSet *, const char *);
	void (*osDestroy)(FcObjectSet *);
	FcFontSet *(*list)(FcConfig *, FcPattern *, FcObjectSet *);
	void (*fsDestroy)(FcFontSet *);
	int (*getString)(FcPattern *, const char *, int, unsigned char **);
	int (*getInt)(FcPattern *, const char *, int, int *);
	CGFontRef (*o2FromProvider)(CGDataProviderRef);
	int ok;
} fc;

static int FcLoad(void)
{
	static int tried;
	if (tried) return fc.ok;
	tried = 1;
	void *onyx = dlopen("/System/Library/PrivateFrameworks/Onyx2D.framework/Onyx2D", MB_RTLD_NOW);
	void *lib = dlopen("/usr/lib/native/libfontconfig.dylib", MB_RTLD_NOW);
	if (!onyx || !lib) { TRACE("Onyx2D or native libfontconfig not found"); return 0; }
	fc.shared = dlsym(onyx, "O2FontSharedFontConfig");
	fc.o2FromProvider = dlsym(onyx, "O2FontCreateWithDataProvider");
	fc.addFile = dlsym(lib, "FcConfigAppFontAddFile");
	fc.addDir = dlsym(lib, "FcConfigAppFontAddDir");
	fc.clear = dlsym(lib, "FcConfigAppFontClear");
	fc.patCreate = dlsym(lib, "FcPatternCreate");
	fc.patDestroy = dlsym(lib, "FcPatternDestroy");
	fc.osCreate = dlsym(lib, "FcObjectSetCreate");
	fc.osAdd = dlsym(lib, "FcObjectSetAdd");
	fc.osDestroy = dlsym(lib, "FcObjectSetDestroy");
	fc.list = dlsym(lib, "FcFontList");
	fc.fsDestroy = dlsym(lib, "FcFontSetDestroy");
	fc.getString = dlsym(lib, "FcPatternGetString");
	fc.getInt = dlsym(lib, "FcPatternGetInteger");
	fc.ok = fc.shared && fc.addFile && fc.addDir && fc.patCreate && fc.osCreate && fc.osAdd && fc.list && fc.getString && fc.getInt;
	if (!fc.ok) TRACE("fontconfig symbols missing");
	return fc.ok;
}

// ---------------------------------------------------------------- paths
// Darling path -> path the native libfontconfig can open (Linux namespace).
static NSString *LinuxPathFor(NSString *path)
{
	if (path == nil) return nil;
	path = [path stringByStandardizingPath];
	if ([path hasPrefix:SYSROOT @"/"]) return [path substringFromIndex:[SYSROOT length]];
	// Inside the prefix (e.g. /Applications/X.app) or elsewhere: copy under Linux /tmp.
	NSFileManager *fm = [NSFileManager defaultManager];
	NSString *dir = [NSString stringWithFormat:SYSROOT @"/tmp/macbox-fonts-%u", (unsigned)getuid()];
	[fm createDirectoryAtPath:dir withIntermediateDirectories:YES attributes:nil error:NULL];
	NSString *dst = [dir stringByAppendingPathComponent:[NSString stringWithFormat:@"%lx-%@", (unsigned long)[path hash], [path lastPathComponent]]];
	// Re-copy when the source changed (a reinstalled app with new fonts must not get the stale file).
	NSDictionary *sa = [fm attributesOfItemAtPath:path error:NULL], *da = [fm attributesOfItemAtPath:dst error:NULL];
	if (da == nil || ![[sa objectForKey:NSFileSize] isEqual:[da objectForKey:NSFileSize]] ||
	    [[sa objectForKey:NSFileModificationDate] compare:[da objectForKey:NSFileModificationDate]] == NSOrderedDescending) {
		[fm removeItemAtPath:dst error:NULL];
		if (![fm copyItemAtPath:path toPath:dst error:NULL]) { TRACE("cannot copy %s", [path UTF8String]); return nil; }
	}
	return [dst substringFromIndex:[SYSROOT length]];
}

static NSString *WriteFontData(NSData *data)
{
	if ([data length] < 12) return nil;
	NSString *dir = [NSString stringWithFormat:SYSROOT @"/tmp/macbox-fonts-%u", (unsigned)getuid()];
	[[NSFileManager defaultManager] createDirectoryAtPath:dir withIntermediateDirectories:YES attributes:nil error:NULL];
	const unsigned char *b = [data bytes];
	BOOL otf = b[0] == 'O' && b[1] == 'T' && b[2] == 'T' && b[3] == 'O';
	NSString *dst = [dir stringByAppendingPathComponent:[NSString stringWithFormat:@"mem-%lx-%lu.%@", (unsigned long)[data hash],
	                                                    (unsigned long)[data length], otf ? @"otf" : @"ttf"]];
	if (![[NSFileManager defaultManager] fileExistsAtPath:dst] && ![data writeToFile:dst atomically:YES]) return nil;
	return [dst substringFromIndex:[SYSROOT length]];
}

// ---------------------------------------------------------------- registry + name table
static NSMutableArray *gRegistered;      // Linux paths we added to O2FontSharedFontConfig
static NSUInteger gGeneration = 1, gTableGeneration;
static NSMutableDictionary *gByName;     // lowercased PostScript / full name -> face dict
static NSMutableDictionary *gByFile;     // Linux file path -> face dict (index 0 only)
static NSMutableDictionary *gFamilies;   // family -> NSMutableArray of PostScript names
static NSLock *gLock;

static BOOL RegisterLinuxFile(NSString *linuxPath, NSString *origin)
{
	if (!FcLoad() || linuxPath == nil) return NO;
	[gLock lock];
	BOOL dup = [gRegistered containsObject:linuxPath];
	BOOL ok = dup ? NO : fc.addFile(fc.shared(), [linuxPath fileSystemRepresentation]) != 0;
	if (ok) { [gRegistered addObject:linuxPath]; gGeneration++; }
	[gLock unlock];
	TRACE("register %s (%s): %s", [linuxPath UTF8String], [origin UTF8String], dup ? "already registered" : ok ? "ok" : "FAILED");
	return ok;
}

static BOOL UnregisterLinuxFile(NSString *linuxPath)
{
	if (!FcLoad() || !fc.clear) return NO;
	[gLock lock];
	BOOL had = [gRegistered containsObject:linuxPath];
	if (had) {
		[gRegistered removeObject:linuxPath];
		fc.clear(fc.shared());                           // fontconfig cannot drop one app font:
		for (NSString *p in gRegistered) fc.addFile(fc.shared(), [p fileSystemRepresentation]);   // clear + re-add
		gGeneration++;
	}
	[gLock unlock];
	return had;
}

static NSString *FcStr(FcPattern *p, const char *obj, int n)
{
	unsigned char *s = NULL;
	if (fc.getString(p, obj, n, &s) != 0 || s == NULL) return nil;
	return [NSString stringWithUTF8String:(const char *)s];
}

static void RebuildTable(void)
{
	if (gTableGeneration == gGeneration && gByName != nil) return;
	NSMutableDictionary *byName = [NSMutableDictionary dictionary], *byFile = [NSMutableDictionary dictionary];
	NSMutableDictionary *families = [NSMutableDictionary dictionary];
	FcPattern *pat = fc.patCreate();
	FcObjectSet *os = fc.osCreate();
	const char *objs[] = { "family", "style", "postscriptname", "fullname", "file", "index", "weight", "slant" };
	for (unsigned i = 0; i < sizeof objs / sizeof *objs; i++) fc.osAdd(os, objs[i]);
	FcFontSet *set = fc.list(fc.shared(), pat, os);
	for (int i = 0; set && i < set->nfont; i++) {
		FcPattern *p = set->fonts[i];
		int index = 0; fc.getInt(p, "index", 0, &index);
		NSString *file = FcStr(p, "file", 0), *family = FcStr(p, "family", 0), *ps = FcStr(p, "postscriptname", 0);
		if (file == nil || family == nil) continue;
		if (index != 0) continue;   // O2Font_freetype always opens face 0 of a file: other faces are unreachable
		NSDictionary *face = @{ @"file" : file, @"family" : family, @"ps" : ps ?: family, @"style" : FcStr(p, "style", 0) ?: @"" };
		if (ps) [byName setObject:face forKey:[ps lowercaseString]];
		for (int n = 0; n < 8; n++) { NSString *full = FcStr(p, "fullname", n); if (!full) break; if (![byName objectForKey:[full lowercaseString]]) [byName setObject:face forKey:[full lowercaseString]]; }
		if (![byFile objectForKey:file]) [byFile setObject:face forKey:file];
		for (int n = 0; n < 8; n++) {
			NSString *fam = FcStr(p, "family", n); if (!fam) break;
			NSMutableArray *names = [families objectForKey:fam];
			if (!names) { names = [NSMutableArray array]; [families setObject:names forKey:fam]; }
			if (ps && ![names containsObject:ps]) [names addObject:ps];
		}
	}
	if (set) fc.fsDestroy(set);
	fc.osDestroy(os); fc.patDestroy(pat);
	[gByName release]; [gByFile release]; [gFamilies release];
	gByName = [byName retain]; gByFile = [byFile retain]; gFamilies = [families retain];
	gTableGeneration = gGeneration;
	TRACE("name table: %lu names, %lu families", (unsigned long)[gByName count], (unsigned long)[gFamilies count]);
}

// ---------------------------------------------------------------- app bundle fonts
static NSArray *FontFilesAt(NSString *path)
{
	BOOL dir = NO;
	if (![[NSFileManager defaultManager] fileExistsAtPath:path isDirectory:&dir]) return @[];
	if (!dir) return @[ path ];
	NSMutableArray *out = [NSMutableArray array];
	for (NSString *f in [[NSFileManager defaultManager] contentsOfDirectoryAtPath:path error:NULL]) {
		NSString *ext = [[f pathExtension] lowercaseString];
		if ([ext isEqual:@"ttf"] || [ext isEqual:@"otf"] || [ext isEqual:@"ttc"] || [ext isEqual:@"otc"] || [ext isEqual:@"dfont"])
			[out addObject:[path stringByAppendingPathComponent:f]];
	}
	return out;
}

static void EnsureAppFonts(void)
{
	static int done;
	if (done || !FcLoad()) return;
	done = 1;
	NSBundle *b = [NSBundle mainBundle];
	NSString *res = [b resourcePath] ?: [b bundlePath];
	NSMutableArray *paths = [NSMutableArray array];
	id ui = [b objectForInfoDictionaryKey:@"UIAppFonts"];          // iOS: paths relative to the bundle (resources)
	if ([ui isKindOfClass:[NSArray class]])
		for (id p in ui) if ([p isKindOfClass:[NSString class]]) {
			NSString *full = [res stringByAppendingPathComponent:p];
			if (![[NSFileManager defaultManager] fileExistsAtPath:full]) full = [[b bundlePath] stringByAppendingPathComponent:p];
			[paths addObjectsFromArray:FontFilesAt(full)];
		}
	id ats = [b objectForInfoDictionaryKey:@"ATSApplicationFontsPath"];   // macOS: relative to Contents/Resources
	NSArray *atsList = [ats isKindOfClass:[NSString class]] ? @[ ats ] : [ats isKindOfClass:[NSArray class]] ? ats : @[];
	for (id p in atsList) if ([p isKindOfClass:[NSString class]]) [paths addObjectsFromArray:FontFilesAt([res stringByAppendingPathComponent:p])];
	for (NSString *p in paths) RegisterLinuxFile(LinuxPathFor(p), @"bundle");
	TRACE("bundle %s: %lu font file(s) from UIAppFonts/ATSApplicationFontsPath", [[b bundlePath] UTF8String], (unsigned long)[paths count]);
}

// ---------------------------------------------------------------- Apple PostScript names
// Apple PostScript family prefix (lowercase, as it appears before '-') -> family name the
// fontconfig map (conf/20-macbox-apple-font-map.conf) knows.
static NSString *AppleFamilyForPSPrefix(NSString *p)
{
	static NSDictionary *t;
	if (!t) t = [@{
		@"helvetica" : @"Helvetica", @"helveticaneue" : @"Helvetica Neue", @"arial" : @"Arial", @"arialmt" : @"Arial",
		@"arialnarrow" : @"Arial Narrow", @"timesnewromanps" : @"Times New Roman", @"timesnewroman" : @"Times New Roman",
		@"timesnewromanpsmt" : @"Times New Roman", @"times" : @"Times", @"georgia" : @"Georgia", @"courier" : @"Courier",
		@"couriernewps" : @"Courier New", @"couriernew" : @"Courier New", @"couriernewpsmt" : @"Courier New", @"menlo" : @"Menlo",
		@"monaco" : @"Monaco", @"sfmono" : @"SF Mono", @"sfprotext" : @"SF Pro Text", @"sfprodisplay" : @"SF Pro Display",
		@"sfpro" : @"SF Pro", @"sfuitext" : @"SF Pro Text", @"sfuidisplay" : @"SF Pro Display", @"sfprorounded" : @"SF Pro Rounded",
		@"sfcompact" : @"SF Pro", @"sfcompacttext" : @"SF Pro Text", @"sfcompactdisplay" : @"SF Pro Display", @"sfcompactrounded" : @"SF Pro Rounded",
		@".sfui" : @"SF Pro", @".sfuitext" : @"SF Pro Text", @".sfuidisplay" : @"SF Pro Display", @".sfnstext" : @"SF Pro Text",
		@".sfnsdisplay" : @"SF Pro Display", @".sfns" : @"SF Pro", @"newyork" : @"New York", @"newyorksmall" : @"New York",
		@"newyorkmedium" : @"New York", @"newyorklarge" : @"New York", @"newyorkextralarge" : @"New York", @"avenir" : @"Avenir",
		@"avenirnext" : @"Avenir Next", @"avenirnextcondensed" : @"Avenir Next Condensed", @"applecoloremoji" : @"Apple Color Emoji",
		@"pingfangsc" : @"PingFang SC", @"pingfangtc" : @"PingFang TC", @"pingfanghk" : @"PingFang HK", @"hiraginosans" : @"Hiragino Sans",
		@"hirakakupron" : @"Hiragino Kaku Gothic ProN", @"hirakakuprosn" : @"Hiragino Kaku Gothic ProN", @"hirakakustdn" : @"Hiragino Kaku Gothic StdN",
		@"hiraminpron" : @"Hiragino Mincho ProN", @"hiraginosansgb" : @"Hiragino Sans GB", @"applesdgothicneo" : @"Apple SD Gothic Neo",
		@"verdana" : @"Verdana", @"trebuchetms" : @"Trebuchet MS", @"tahoma" : @"Tahoma", @"lucidagrande" : @"Lucida Grande",
		@"gillsans" : @"Gill Sans", @"futura" : @"Futura", @"optima" : @"Optima", @"palatino" : @"Palatino", @"baskerville" : @"Baskerville",
		@"didot" : @"Didot", @"americantypewriter" : @"American Typewriter", @"markerfelt" : @"Marker Felt", @"chalkboardse" : @"Chalkboard SE",
		@"noteworthy" : @"Noteworthy", @"geneva" : @"Geneva", @"applesymbols" : @"Apple Symbols", @"symbol" : @"Symbol",
		@"applesystemuifont" : @".AppleSystemUIFont", @".applesystemuifont" : @".AppleSystemUIFont",
	} retain];
	return [t objectForKey:p];
}

// "Helvetica-BoldOblique", "HelveticaNeue-Medium", "TimesNewRomanPS-BoldMT", "HiraginoSans-W6" ->
// "Helvetica:weight=200:slant=110" (fontconfig pattern) or nil when the prefix is not an Apple family.
static NSString *ApplePSPattern(NSString *name)
{
	NSRange dash = [name rangeOfString:@"-" options:NSBackwardsSearch];
	NSString *prefix = dash.location == NSNotFound ? name : [name substringToIndex:dash.location];
	NSString *style = dash.location == NSNotFound ? @"" : [[name substringFromIndex:dash.location + 1] lowercaseString];
	NSString *lp = [[prefix lowercaseString] stringByReplacingOccurrencesOfString:@" " withString:@""];
	NSString *fam = AppleFamilyForPSPrefix(lp);
	if (!fam && [lp hasSuffix:@"mt"]) fam = AppleFamilyForPSPrefix([lp substringToIndex:[lp length] - 2]);
	if (!fam && [lp hasSuffix:@"ps"]) fam = AppleFamilyForPSPrefix([lp substringToIndex:[lp length] - 2]);
	if (!fam) return nil;
	if ([style hasSuffix:@"mt"]) style = [style substringToIndex:[style length] - 2];
	int weight = 80, slant = 0;   // fontconfig: thin 0, extralight 40, light 50, regular 80, medium 100, semibold 180, bold 200, heavy 210
	struct { const char *k; int w; } W[] = { { "ultralight", 40 }, { "extralight", 40 }, { "thin", 0 }, { "light", 50 }, { "book", 75 },
	                                        { "medium", 100 }, { "semibold", 180 }, { "demibold", 180 }, { "demi", 180 }, { "extrabold", 205 },
	                                        { "heavy", 210 }, { "black", 210 }, { "bold", 200 }, { "condensedbold", 200 } };
	for (unsigned i = 0; i < sizeof W / sizeof *W; i++) if ([style rangeOfString:@(W[i].k)].location != NSNotFound) { weight = W[i].w; break; }
	if ([style length] == 2 && [style characterAtIndex:0] == 'w') {   // Hiragino W0..W9
		int n = [style characterAtIndex:1] - '0';
		weight = n <= 1 ? 40 : n <= 3 ? 80 : n <= 5 ? 100 : n <= 6 ? 180 : 200;
	}
	if ([style rangeOfString:@"italic"].location != NSNotFound) slant = 100;
	if ([style rangeOfString:@"oblique"].location != NSNotFound) slant = 110;
	return [NSString stringWithFormat:@"%@:weight=%d:slant=%d", fam, weight, slant];
}

// ---------------------------------------------------------------- +[O2Font_freetype filenameForPattern:]
static IMP sOrigFilename;
static NSString *CallOrigFilename(Class c, NSString *p) { return ((NSString * (*)(id, SEL, id))sOrigFilename)(c, @selector(filenameForPattern:), p); }

static NSDictionary *FaceForName(NSString *name)
{
	if (!FcLoad() || [name length] == 0) return nil;
	EnsureAppFonts();
	[gLock lock];
	RebuildTable();
	NSDictionary *face = [[[gByName objectForKey:[name lowercaseString]] retain] autorelease];
	[gLock unlock];
	return face;
}

static NSString *MacboxFilenameForPattern(id self, SEL _cmd, NSString *pattern)
{
	if (pattern == nil || [pattern rangeOfString:@":"].location != NSNotFound || [pattern rangeOfString:@"="].location != NSNotFound)
		return CallOrigFilename(self, pattern);
	NSDictionary *face = FaceForName(pattern);
	if (face) { TRACE("'%s' -> %s (exact PostScript/full name)", [pattern UTF8String], [[face objectForKey:@"file"] UTF8String]); return [face objectForKey:@"file"]; }
	NSString *ap = ApplePSPattern(pattern);
	if (ap) {
		NSString *f = CallOrigFilename(self, ap);
		TRACE("'%s' -> '%s' -> %s (Apple name map)", [pattern UTF8String], [ap UTF8String], [f UTF8String]);
		return f;
	}
	return CallOrigFilename(self, pattern);
}

// -[NSFont familyName]: Cocotron returns the raw name ("Lato-Bold") when the name is not a family,
// and for multi-word names drops words until any family "matches" ("Liberation Serif" ->
// "Liberation", "Times New Roman" -> "Times New"), because its family lookup goes through
// FcFontMatch, which always matches. Answer from fontconfig's own data instead.
static IMP sOrigFamilyName;
static NSString *MacboxNSFontFamilyName(id self, SEL _cmd)
{
	NSString *fontName = ((NSString * (*)(id, SEL))objc_msgSend)(self, @selector(fontName));
	if (FcLoad() && [fontName length]) {
		EnsureAppFonts();
		[gLock lock];
		RebuildTable();
		BOOL isFamily = [gFamilies objectForKey:fontName] != nil;
		[gLock unlock];
		if (isFamily) return fontName;                       // "Lato", "Liberation Serif"
		NSDictionary *face = FaceForName(fontName);           // PostScript or full name of a real face
		if (face) return [face objectForKey:@"family"];
		NSString *ap = ApplePSPattern(fontName);              // Apple name: report the family the app asked for
		if (ap) return [[ap componentsSeparatedByString:@":"] objectAtIndex:0];
	}
	return ((NSString * (*)(id, SEL))sOrigFamilyName)(self, _cmd);
}

// +[NSFont fontWithName:size:]: Cocotron caches NSFonts by (name, size) and never invalidates, so a
// font requested before CTFontManagerRegister* (or before bundle fonts load) keeps the fallback face
// (measured in E2B: same object, fallback width, after registration). Each font remembers the file
// it resolved to and the registration generation; when registrations changed and the name now
// resolves to another file, the stale entry is evicted (+removeFontFromCache:) and rebuilt.
static IMP sOrigFontWithName;
static const char kFontInfoKey = 0;
static NSString *ResolveNow(NSString *name)
{
	Class c = NSClassFromString(@"O2Font_freetype");
	return c ? ((NSString * (*)(id, SEL, id))objc_msgSend)(c, @selector(filenameForPattern:), name) : nil;
}
static id MacboxFontWithName(id self, SEL _cmd, NSString *name, CGFloat size)
{
	id f = ((id (*)(id, SEL, id, CGFloat))sOrigFontWithName)(self, _cmd, name, size);
	if (f == nil || name == nil) return f;
	NSDictionary *info = objc_getAssociatedObject(f, &kFontInfoKey);
	NSUInteger gen = gGeneration;
	if (info && [[info objectForKey:@"gen"] unsignedIntegerValue] == gen) return f;
	NSString *now = ResolveNow(name) ?: @"";
	if (info && ![[info objectForKey:@"file"] isEqual:now]) {
		TRACE("'%s' %.1f: cached font was %s, now %s: rebuilding", [name UTF8String], size, [[info objectForKey:@"file"] UTF8String], [now UTF8String]);
		if ([self respondsToSelector:@selector(removeFontFromCache:)]) [self performSelector:@selector(removeFontFromCache:) withObject:f];
		f = ((id (*)(id, SEL, id, CGFloat))sOrigFontWithName)(self, _cmd, name, size);
	}
	if (f) objc_setAssociatedObject(f, &kFontInfoKey, @{ @"gen" : @(gen), @"file" : now }, OBJC_ASSOCIATION_RETAIN);
	return f;
}

// ---------------------------------------------------------------- CoreText / CoreGraphics replacements
static CFErrorRef MakeError(long code, NSString *what)
{
	NSError *e = [[NSError alloc] initWithDomain:@"com.apple.CoreText.CTFontManagerErrorDomain" code:code
	                                    userInfo:@{ @"NSDescription" : what ?: @"" }];
	return (CFErrorRef)e;   // +1, caller releases (Create rule)
}

static bool mb_RegisterFontsForURL(CFURLRef url, CTFontManagerScope scope, CFErrorRef *error)
{
	NSString *path = [(NSURL *)url path];
	if (path == nil || ![[NSFileManager defaultManager] fileExistsAtPath:path]) { if (error) *error = MakeError(101, path); return false; }
	NSArray *files = FontFilesAt(path);
	bool any = false;
	for (NSString *f in files) any |= RegisterLinuxFile(LinuxPathFor(f), @"CTFontManagerRegisterFontsForURL");
	if (!any && error) *error = MakeError([files count] ? 105 : 103, path);   // already registered / unrecognized
	return any;
}

static bool mb_UnregisterFontsForURL(CFURLRef url, CTFontManagerScope scope, CFErrorRef *error)
{
	bool any = false;
	for (NSString *f in FontFilesAt([(NSURL *)url path])) any |= UnregisterLinuxFile(LinuxPathFor(f));
	if (!any && error) *error = MakeError(201, [(NSURL *)url path]);   // not registered
	return any;
}

static NSString *GraphicsFontFile(CGFontRef font)
{
	if (font == NULL) return nil;
	Ivar iv = class_getInstanceVariable(object_getClass((id)font), "_provider");
	CGDataProviderRef prov = iv ? (CGDataProviderRef)object_getIvar((id)font, iv) : NULL;
	if (prov == NULL) return nil;   // a font created by name is already in fontconfig
	CFDataRef data = CGDataProviderCopyData(prov);
	NSString *file = data ? WriteFontData((NSData *)data) : nil;
	if (data) CFRelease(data);
	return file;
}

static bool mb_RegisterGraphicsFont(CGFontRef font, CFErrorRef *error)
{
	NSString *file = GraphicsFontFile(font);
	if (file == nil) { if (error) *error = MakeError(file ? 105 : 104, @"CGFont has no data"); return false; }
	bool ok = RegisterLinuxFile(file, @"CTFontManagerRegisterGraphicsFont");
	if (!ok && error) *error = MakeError(105, file);
	return ok;
}

static bool mb_UnregisterGraphicsFont(CGFontRef font, CFErrorRef *error)
{
	NSString *file = GraphicsFontFile(font);
	bool ok = file && UnregisterLinuxFile(file);
	if (!ok && error) *error = MakeError(201, file);
	return ok;
}

static NSArray *AllFamilies(void)
{
	if (!FcLoad()) return @[];
	EnsureAppFonts();
	[gLock lock];
	RebuildTable();
	NSArray *r = [[gFamilies allKeys] sortedArrayUsingSelector:@selector(caseInsensitiveCompare:)];
	[gLock unlock];
	return r;
}

static CFArrayRef mb_CopyAvailableFontFamilyNames(void) { return (CFArrayRef)[AllFamilies() retain]; }

static CGFontRef mb_CGFontCreateWithDataProvider(CGDataProviderRef provider)
{
	if (provider == NULL || !FcLoad() || fc.o2FromProvider == NULL) return NULL;
	return fc.o2FromProvider(provider);   // O2Font_freetype -initWithDataProvider: (FT_New_Memory_Face); keeps the provider
}

__attribute__((used, section("__DATA,__interpose"))) static const struct { const void *replacement, *replacee; } kInterpose[] = {
	{ (const void *)mb_RegisterFontsForURL, (const void *)CTFontManagerRegisterFontsForURL },
	{ (const void *)mb_RegisterGraphicsFont, (const void *)CTFontManagerRegisterGraphicsFont },
	{ (const void *)mb_UnregisterGraphicsFont, (const void *)CTFontManagerUnregisterGraphicsFont },
	{ (const void *)mb_CopyAvailableFontFamilyNames, (const void *)CTFontManagerCopyAvailableFontFamilyNames },
	{ (const void *)mb_CGFontCreateWithDataProvider, (const void *)CGFontCreateWithDataProvider },
};
// CTFontManagerUnregisterFontsForURL is not exported by Darling's CoreText (so no app can bind to
// it); mb_UnregisterFontsForURL is exported from this dylib as MacboxCTFontManagerUnregisterFontsForURL.
bool MacboxCTFontManagerUnregisterFontsForURL(CFURLRef url, CTFontManagerScope scope, CFErrorRef *error) { return mb_UnregisterFontsForURL(url, scope, error); }

// ---------------------------------------------------------------- UIFont additions
static NSString *UIFontFamilyName(id self, SEL _cmd)
{
	id ns = [self respondsToSelector:@selector(nsFont)] ? [self performSelector:@selector(nsFont)] : nil;
	return ns ? ((NSString * (*)(id, SEL))objc_msgSend)(ns, @selector(familyName)) : nil;
}
static NSArray *UIFontFamilyNames(id self, SEL _cmd) { return AllFamilies(); }
static NSArray *UIFontNamesForFamily(id self, SEL _cmd, NSString *family)
{
	if (!FcLoad()) return @[];
	EnsureAppFonts();
	[gLock lock];
	RebuildTable();
	NSArray *r = [[[gFamilies objectForKey:family] copy] autorelease] ?: @[];
	[gLock unlock];
	return r;
}

// ================================================================ SF Symbols fallback
static NSDictionary *gSymbolMap;   // name -> entry (see symbols/sf-symbols-map.json)
static NSDictionary *gSymbolSources;
static NSMutableDictionary *gIconFonts;   // "phosphor:bold" -> CGFont (NSValue)
static NSMutableSet *gLoggedUnmapped;

static NSString *FontsHomeLinux(void)
{
	const char *h = getenv("MACBOX_FONTS_HOME");
	return h && *h ? [NSString stringWithUTF8String:h] : @"/usr/local/share/macbox-fonts";
}

static void LoadSymbolMap(void)
{
	if (gSymbolMap) return;
	const char *m = getenv("MACBOX_SYMBOLS_MAP");
	NSString *path = m && *m ? [NSString stringWithUTF8String:m] : [SYSROOT stringByAppendingString:[FontsHomeLinux() stringByAppendingPathComponent:@"symbols/sf-symbols-map.json"]];
	NSData *d = [NSData dataWithContentsOfFile:path];
	NSDictionary *j = d ? [NSJSONSerialization JSONObjectWithData:d options:0 error:NULL] : nil;
	gSymbolMap = [[j objectForKey:@"symbols"] retain] ?: [@{} retain];
	gSymbolSources = [[j objectForKey:@"sources"] retain] ?: [@{} retain];
	gIconFonts = [[NSMutableDictionary alloc] init];
	gLoggedUnmapped = [[NSMutableSet alloc] init];
	TRACE("symbol map %s: %lu names", [path UTF8String], (unsigned long)[gSymbolMap count]);
}

// weight index: 1 ultraLight .. 4 regular .. 9 black (UIImageSymbolWeight numbering)
static NSString *VariantFor(NSDictionary *e, int weight)
{
	BOOL fill = [[e objectForKey:@"fill"] boolValue];
	if ([[e objectForKey:@"set"] isEqual:@"phosphor"]) {
		if (fill) return @"fill";
		return weight <= 2 ? @"thin" : weight == 3 ? @"light" : weight <= 5 ? @"regular" : @"bold";
	}
	if (fill) return @"filled";
	return weight <= 2 ? @"200" : weight <= 4 ? @"300" : @"400";
}

static CGFontRef IconFont(NSString *set, NSString *variant)
{
	NSString *key = [NSString stringWithFormat:@"%@:%@", set, variant];
	NSValue *v = [gIconFonts objectForKey:key];
	if (v) return (CGFontRef)[v pointerValue];
	NSString *file = [[[gSymbolSources objectForKey:set] objectForKey:@"fonts"] objectForKey:variant];
	if (!file || !FcLoad()) return NULL;
	NSString *linux = [[FontsHomeLinux() stringByAppendingPathComponent:@"icons"] stringByAppendingPathComponent:file];
	RegisterLinuxFile(linux, @"icon font");
	CGFontRef f = CGFontCreateWithFontName((CFStringRef)[@":file=" stringByAppendingString:linux]);
	[gIconFonts setObject:[NSValue valueWithPointer:f] forKey:key];
	return f;
}

typedef struct { CGFloat r, g, b, a; } MBColor;

// Byte positions of R, G, B and A in a kMBImageAlphaPremultipliedLast bitmap as this CoreGraphics
// lays it out (probed once by filling 1x1 contexts with pure red, green and blue).
static void ByteOrder(int *r, int *g, int *b, int *a)
{
	static int o[4] = { -1, -1, -1, -1 };
	if (o[0] < 0) {
		unsigned char px[3][4];
		CGFloat cols[3][3] = { { 1, 0, 0 }, { 0, 1, 0 }, { 0, 0, 1 } };
		for (int k = 0; k < 3; k++) {
			CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
			CGContextRef c = CGBitmapContextCreate(NULL, 1, 1, 8, 4, cs, kMBImageAlphaPremultipliedLast);
			CGColorSpaceRelease(cs);
			memset(CGBitmapContextGetData(c), 0, 4);
			CGContextSetRGBFillColor(c, cols[k][0], cols[k][1], cols[k][2], 1);
			CGContextFillRect(c, CGRectMake(0, 0, 1, 1));
			memcpy(px[k], CGBitmapContextGetData(c), 4);
			CGContextRelease(c);
		}
		int ok = 1;
		for (int i = 0; i < 4; i++) {
			int on = (px[0][i] > 127) + (px[1][i] > 127) + (px[2][i] > 127);
			if (on == 3) o[3] = i;
			else if (on == 1) o[px[0][i] > 127 ? 0 : px[1][i] > 127 ? 1 : 2] = i;
		}
		for (int i = 0; i < 4; i++) if (o[i] < 0) ok = 0;
		if (!ok) { o[0] = 0; o[1] = 1; o[2] = 2; o[3] = 3; }
		TRACE("bitmap byte order R%d G%d B%d A%d%s", o[0], o[1], o[2], o[3], ok ? "" : " (probe failed; assuming RGBA)");
	}
	*r = o[0]; *g = o[1]; *b = o[2]; *a = o[3];
}

// Draws `name` into a new premultiplied RGBA bitmap of side `px`; returns a +1 CGImage.
static CGImageRef RenderSymbol(NSString *name, CGFloat pointSize, int weight, int scale, MBColor col, BOOL *mapped)
{
	LoadSymbolMap();
	CGFloat factor = scale == 1 ? 0.78 : scale == 3 ? 1.29 : 1.0;   // small / medium / large
	size_t px = (size_t)(pointSize * 1.2 * factor + 0.5); if (px < 8) px = 8;
	NSDictionary *e = [gSymbolMap objectForKey:name];
	CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
	CGContextRef c = CGBitmapContextCreate(NULL, px, px, 8, px * 4, cs, kMBImageAlphaPremultipliedLast);
	CGColorSpaceRelease(cs);
	if (!c) return NULL;
	CGContextSetRGBFillColor(c, col.r, col.g, col.b, col.a);
	CGContextSetRGBStrokeColor(c, col.r, col.g, col.b, col.a);
	CGFontRef font = e ? IconFont([e objectForKey:@"set"], VariantFor(e, weight)) : NULL;
	*mapped = font != NULL;
	if (font) {
		UniChar ch = (UniChar)[[e objectForKey:@"cp"] unsignedIntValue];
		CGGlyph g = 0;
		CTFontRef ct = CTFontCreateWithGraphicsFont(font, px, NULL, NULL);
		CTFontGetGlyphsForCharacters(ct, &ch, &g, 1);
		if (ct) CFRelease(ct);
		// Draw the glyph once, in opaque white, at the em-box size into a 2x scratch and use it as a
		// coverage mask, then centre the ink in the final bitmap and tint it. Channel positions come
		// from ByteOrder(): Darling's CoreGraphics stores this format as A,B,G,R in memory (probed in
		// E2B), so assuming R,G,B,A made black ink look empty.
		// Icon fonts put their em box at different baselines: scale is kept, only position moves.
		size_t sp = px * 2;
		CGColorSpaceRef cs2 = CGColorSpaceCreateDeviceRGB();
		CGContextRef s = CGBitmapContextCreate(NULL, sp, sp, 8, sp * 4, cs2, kMBImageAlphaPremultipliedLast);
		CGColorSpaceRelease(cs2);
		memset(CGBitmapContextGetData(s), 0, sp * sp * 4);
		CGContextSetRGBFillColor(s, 1, 1, 1, 1);
		CGContextSetFont(s, font); CGContextSetFontSize(s, px * 0.92);
		CGContextShowGlyphsAtPoint(s, px / 2.0, px / 2.0, &g, 1);
		unsigned char *sb = CGBitmapContextGetData(s), *db = CGBitmapContextGetData(c);
		int ri, gi, bi, ai;
		ByteOrder(&ri, &gi, &bi, &ai);
		long x0 = sp, y0 = sp, x1 = -1, y1 = -1;
		for (long y = 0; y < (long)sp; y++) for (long x = 0; x < (long)sp; x++) {
			unsigned char *q = sb + (y * sp + x) * 4;
			if (q[0] | q[1] | q[2] | q[3]) { if (x < x0) x0 = x; if (x > x1) x1 = x; if (y < y0) y0 = y; if (y > y1) y1 = y; }
		}
		if (x1 >= 0) {
			long dx = ((long)px - (x1 - x0 + 1)) / 2 - x0, dy = ((long)px - (y1 - y0 + 1)) / 2 - y0;
			for (long y = y0; y <= y1; y++) for (long x = x0; x <= x1; x++) {
				long tx = x + dx, ty = y + dy;
				if (tx < 0 || ty < 0 || tx >= (long)px || ty >= (long)px) continue;
				unsigned char *q = sb + (y * sp + x) * 4, *d = db + (ty * px + tx) * 4;
				unsigned cov = q[0]; if (q[1] > cov) cov = q[1]; if (q[2] > cov) cov = q[2]; if (q[3] > cov) cov = q[3];
				double a = col.a * cov / 255.0;
				d[ri] = (unsigned char)(col.r * a * 255 + 0.5); d[gi] = (unsigned char)(col.g * a * 255 + 0.5);
				d[bi] = (unsigned char)(col.b * a * 255 + 0.5); d[ai] = (unsigned char)(a * 255 + 0.5);
			}
		}
		CGContextRelease(s);
	} else {
		// Placeholder: a dashed-looking box with a diagonal cross, so a missing icon is visible.
		CGFloat m = px * 0.12, w = px - 2 * m;
		CGContextSetLineWidth(c, px > 24 ? 2 : 1);
		CGContextStrokeRect(c, CGRectMake(m, m, w, w));
		CGContextMoveToPoint(c, m, m); CGContextAddLineToPoint(c, m + w, m + w);
		CGContextMoveToPoint(c, m, m + w); CGContextAddLineToPoint(c, m + w, m);
		CGContextStrokePath(c);
		if (![gLoggedUnmapped containsObject:name ?: @""]) {
			[gLoggedUnmapped addObject:name ?: @""];
			fprintf(stderr, "[macbox-symbols] no open icon for SF Symbol '%s': drawing a placeholder\n", [name UTF8String]);
		}
	}
	CGImageRef img = CGBitmapContextCreateImage(c);
	CGContextRelease(c);
	return img;
}

// ---- configuration objects (created only when the OS classes are missing) ----
static const char kCfgKey = 0, kSymKey = 0;
static id CfgNew(Class cls, CGFloat pt, int weight, int scale, id color)
{
	id o = [[[cls alloc] init] autorelease];
	NSMutableDictionary *d = [NSMutableDictionary dictionary];
	if (pt > 0) [d setObject:@(pt) forKey:@"pt"];
	if (weight) [d setObject:@(weight) forKey:@"w"];
	if (scale > 0) [d setObject:@(scale) forKey:@"s"];
	if (color) [d setObject:color forKey:@"c"];
	objc_setAssociatedObject(o, &kCfgKey, d, OBJC_ASSOCIATION_RETAIN);
	return o;
}
static NSDictionary *CfgOf(id o) { return o ? objc_getAssociatedObject(o, &kCfgKey) : nil; }
static int UIWeight(long w) { return w <= 0 ? 0 : (int)w; }   // UIImageSymbolWeight: 1 ultraLight .. 4 regular .. 9 black
static int NSWeightToIndex(CGFloat w)
{
	return w <= -0.7 ? 1 : w <= -0.5 ? 2 : w <= -0.3 ? 3 : w < 0.15 ? 4 : w < 0.27 ? 5 : w < 0.35 ? 6 : w < 0.5 ? 7 : w < 0.6 ? 8 : 9;
}
static long ScaleArg(long s) { return s; }

static id UICfgPointSize(Class c, SEL _cmd, CGFloat p) { return CfgNew(c, p, 0, 0, nil); }
static id UICfgPointSizeWeight(Class c, SEL _cmd, CGFloat p, long w) { return CfgNew(c, p, UIWeight(w), 0, nil); }
static id UICfgPointSizeWeightScale(Class c, SEL _cmd, CGFloat p, long w, long s) { return CfgNew(c, p, UIWeight(w), (int)ScaleArg(s), nil); }
static id UICfgWeight(Class c, SEL _cmd, long w) { return CfgNew(c, 0, UIWeight(w), 0, nil); }
static id UICfgScale(Class c, SEL _cmd, long s) { return CfgNew(c, 0, 0, (int)s, nil); }
static id UICfgTextStyle(Class c, SEL _cmd, id style) { return CfgNew(c, 17, 0, 0, nil); }
static id UICfgFont(Class c, SEL _cmd, id font) { return CfgNew(c, [font respondsToSelector:@selector(pointSize)] ? ((CGFloat (*)(id, SEL))objc_msgSend)(font, @selector(pointSize)) : 17, 0, 0, nil); }
static id UICfgColor(Class c, SEL _cmd, id color) { return CfgNew(c, 0, 0, 0, color); }
static id UICfgPalette(Class c, SEL _cmd, NSArray *colors) { return CfgNew(c, 0, 0, 0, [colors count] ? [colors objectAtIndex:0] : nil); }
static id UICfgPlain(Class c, SEL _cmd) { return CfgNew(c, 0, 0, 0, nil); }
static id CfgApply(id self, SEL _cmd, id other)
{
	NSMutableDictionary *d = [NSMutableDictionary dictionaryWithDictionary:CfgOf(self) ?: @{}];
	[d addEntriesFromDictionary:CfgOf(other) ?: @{}];
	id o = [[[[self class] alloc] init] autorelease];
	objc_setAssociatedObject(o, &kCfgKey, d, OBJC_ASSOCIATION_RETAIN);
	return o;
}
static id NSCfgPointSizeWeight(Class c, SEL _cmd, CGFloat p, CGFloat w) { return CfgNew(c, p, NSWeightToIndex(w), 0, nil); }
static id NSCfgPointSizeWeightScale(Class c, SEL _cmd, CGFloat p, CGFloat w, long s) { return CfgNew(c, p, NSWeightToIndex(w), (int)s, nil); }

static MBColor ColorOf(id color)
{
	MBColor m = { 0, 0, 0, 1 };
	if (color == nil) return m;
	CGFloat r = 0, g = 0, b = 0, a = 1;
	if ([color respondsToSelector:@selector(getRed:green:blue:alpha:)]) {
		@try { ((void (*)(id, SEL, CGFloat *, CGFloat *, CGFloat *, CGFloat *))objc_msgSend)(color, @selector(getRed:green:blue:alpha:), &r, &g, &b, &a); }
		@catch (id ex) { return m; }
		m.r = r; m.g = g; m.b = b; m.a = a;
	}
	return m;
}

static id SymbolImageObject(BOOL ui, NSString *name, NSDictionary *cfg)
{
	CGFloat pt = cfg[@"pt"] ? [cfg[@"pt"] doubleValue] : (ui ? 17 : 13);
	int w = cfg[@"w"] ? [cfg[@"w"] intValue] : 4, s = cfg[@"s"] ? [cfg[@"s"] intValue] : 2;
	BOOL mapped = NO;
	CGImageRef img = RenderSymbol(name, pt, w, s, ColorOf(cfg[@"c"]), &mapped);
	if (!img) return nil;
	id out;
	if (ui) {
		out = ((id (*)(id, SEL, CGImageRef, CGFloat, long))objc_msgSend)(NSClassFromString(@"UIImage"), @selector(imageWithCGImage:scale:orientation:), img, 1.0, 0L);
	} else {
		out = [NSClassFromString(@"NSImage") alloc];
		out = ((id (*)(id, SEL, CGImageRef, NSSize))objc_msgSend)(out, @selector(initWithCGImage:size:), img, NSMakeSize(CGImageGetWidth(img), CGImageGetHeight(img)));
		[out autorelease];
		if ([out respondsToSelector:@selector(setTemplate:)]) ((void (*)(id, SEL, BOOL))objc_msgSend)(out, @selector(setTemplate:), YES);
	}
	CGImageRelease(img);
	if (out) objc_setAssociatedObject(out, &kSymKey, @{ @"name" : name ?: @"", @"cfg" : cfg ?: @{}, @"mapped" : @(mapped) }, OBJC_ASSOCIATION_RETAIN);
	TRACE("symbol '%s' %s pt=%.0f weight=%d scale=%d", [name UTF8String], mapped ? "mapped" : "PLACEHOLDER", pt, w, s);
	return out;
}

static id UIImageSystemNamed(Class c, SEL _cmd, NSString *name) { return SymbolImageObject(YES, name, nil); }
static id UIImageSystemNamedCfg(Class c, SEL _cmd, NSString *name, id cfg) { return SymbolImageObject(YES, name, CfgOf(cfg)); }
static id UIImageSystemNamedCfgTraits(Class c, SEL _cmd, NSString *name, id cfg, id traits) { return SymbolImageObject(YES, name, CfgOf(cfg)); }
static id UIImageSystemNamedTraits(Class c, SEL _cmd, NSString *name, id traits) { return SymbolImageObject(YES, name, nil); }
static id SymReapply(id self, BOOL ui, NSDictionary *extra)
{
	NSDictionary *sym = objc_getAssociatedObject(self, &kSymKey);
	if (!sym) return self;
	NSMutableDictionary *cfg = [NSMutableDictionary dictionaryWithDictionary:sym[@"cfg"]];
	[cfg addEntriesFromDictionary:extra ?: @{}];
	return SymbolImageObject(ui, sym[@"name"], cfg);
}
static id UIImageWithCfg(id self, SEL _cmd, id cfg) { return SymReapply(self, YES, CfgOf(cfg)); }
static id UIImageWithTint(id self, SEL _cmd, id color) { return color ? SymReapply(self, YES, @{ @"c" : color }) : self; }
static id UIImageWithRenderingMode(id self, SEL _cmd, long mode) { return self; }
static BOOL UIImageIsSymbol(id self, SEL _cmd) { return objc_getAssociatedObject(self, &kSymKey) != nil; }
static id NSImageSymbolNamed(Class c, SEL _cmd, NSString *name, NSString *desc) { return SymbolImageObject(NO, name, nil); }
static id NSImageSymbolNamedVar(Class c, SEL _cmd, NSString *name, double v, NSString *desc) { return SymbolImageObject(NO, name, nil); }
static id NSImageWithCfg(id self, SEL _cmd, id cfg) { return SymReapply(self, NO, CfgOf(cfg)); }
// -[NSImage drawInRect:] (macOS 10.9+) is missing from Cocotron; apps that draw symbol images with it
// would raise "unrecognized selector" on every redraw. Apple defines it as the full-image,
// source-over draw with respectFlipped:YES. Cocotron's ...respectFlipped:hints: is a printf("STUB")
// that ignores the flag, so the flip for flipped views (every UIKit view, most AppKit layouts) is
// done here around the 4-argument draw.
static void NSImageDrawInRect(id self, SEL _cmd, NSRect r)
{
	id gc = ((id (*)(id, SEL))objc_msgSend)(NSClassFromString(@"NSGraphicsContext"), @selector(currentContext));
	BOOL flipped = gc && ((BOOL (*)(id, SEL))objc_msgSend)(gc, @selector(isFlipped));
	CGContextRef c = gc ? (CGContextRef)((void *(*)(id, SEL))objc_msgSend)(gc, @selector(graphicsPort)) : NULL;
	SEL four = @selector(drawInRect:fromRect:operation:fraction:);
	if (flipped && c) {
		CGContextSaveGState(c);
		CGContextTranslateCTM(c, r.origin.x, r.origin.y + r.size.height);
		CGContextScaleCTM(c, 1, -1);
		((void (*)(id, SEL, NSRect, NSRect, long, CGFloat))objc_msgSend)(self, four, NSMakeRect(0, 0, r.size.width, r.size.height), NSZeroRect, 2L /* SourceOver */, 1.0);
		CGContextRestoreGState(c);
	} else {
		((void (*)(id, SEL, NSRect, NSRect, long, CGFloat))objc_msgSend)(self, four, r, NSZeroRect, 2L, 1.0);
	}
}

static void AddMethod(Class cls, SEL sel, IMP imp, const char *types, BOOL meta)
{
	Class target = meta ? object_getClass((id)cls) : cls;
	if (class_getInstanceMethod(target, sel) == NULL) class_addMethod(target, sel, imp, types);   // only when missing
}

static Class EnsureCfgClass(const char *name)
{
	Class c = objc_getClass(name);
	if (c) return c;
	c = objc_allocateClassPair([NSObject class], name, 0);
	objc_registerClassPair(c);
	return c;
}

static void InstallSymbols(void)
{
	Class ui = NSClassFromString(@"UIImage"), ns = NSClassFromString(@"NSImage");
	if (ui) {
		Class cfg = EnsureCfgClass("UIImageSymbolConfiguration");
		AddMethod(cfg, @selector(configurationWithPointSize:), (IMP)UICfgPointSize, "@@:d", YES);
		AddMethod(cfg, @selector(configurationWithPointSize:weight:), (IMP)UICfgPointSizeWeight, "@@:dq", YES);
		AddMethod(cfg, @selector(configurationWithPointSize:weight:scale:), (IMP)UICfgPointSizeWeightScale, "@@:dqq", YES);
		AddMethod(cfg, @selector(configurationWithWeight:), (IMP)UICfgWeight, "@@:q", YES);
		AddMethod(cfg, @selector(configurationWithScale:), (IMP)UICfgScale, "@@:q", YES);
		AddMethod(cfg, @selector(configurationWithTextStyle:), (IMP)UICfgTextStyle, "@@:@", YES);
		AddMethod(cfg, @selector(configurationWithTextStyle:scale:), (IMP)UICfgTextStyle, "@@:@q", YES);
		AddMethod(cfg, @selector(configurationWithFont:), (IMP)UICfgFont, "@@:@", YES);
		AddMethod(cfg, @selector(configurationWithFont:scale:), (IMP)UICfgFont, "@@:@q", YES);
		AddMethod(cfg, @selector(configurationWithHierarchicalColor:), (IMP)UICfgColor, "@@:@", YES);
		AddMethod(cfg, @selector(configurationWithPaletteColors:), (IMP)UICfgPalette, "@@:@", YES);
		AddMethod(cfg, @selector(configurationPreferringMulticolor), (IMP)UICfgPlain, "@@:", YES);
		AddMethod(cfg, @selector(configurationPreferringMonochrome), (IMP)UICfgPlain, "@@:", YES);
		AddMethod(cfg, @selector(unspecifiedConfiguration), (IMP)UICfgPlain, "@@:", YES);
		AddMethod(cfg, @selector(configurationByApplyingConfiguration:), (IMP)CfgApply, "@@:@", NO);
		AddMethod(ui, @selector(systemImageNamed:), (IMP)UIImageSystemNamed, "@@:@", YES);
		AddMethod(ui, @selector(systemImageNamed:withConfiguration:), (IMP)UIImageSystemNamedCfg, "@@:@@", YES);
		AddMethod(ui, @selector(systemImageNamed:compatibleWithTraitCollection:), (IMP)UIImageSystemNamedTraits, "@@:@@", YES);
		AddMethod(ui, @selector(systemImageNamed:withConfiguration:compatibleWithTraitCollection:), (IMP)UIImageSystemNamedCfgTraits, "@@:@@@", YES);
		AddMethod(ui, @selector(imageWithConfiguration:), (IMP)UIImageWithCfg, "@@:@", NO);
		AddMethod(ui, @selector(imageByApplyingSymbolConfiguration:), (IMP)UIImageWithCfg, "@@:@", NO);
		AddMethod(ui, @selector(imageWithTintColor:), (IMP)UIImageWithTint, "@@:@", NO);
		AddMethod(ui, @selector(imageWithTintColor:renderingMode:), (IMP)UIImageWithTint, "@@:@q", NO);
		AddMethod(ui, @selector(imageWithRenderingMode:), (IMP)UIImageWithRenderingMode, "@@:q", NO);
		AddMethod(ui, @selector(isSymbolImage), (IMP)UIImageIsSymbol, "c@:", NO);
	}
	if (ns) {
		Class cfg = EnsureCfgClass("NSImageSymbolConfiguration");
		AddMethod(cfg, @selector(configurationWithPointSize:weight:), (IMP)NSCfgPointSizeWeight, "@@:dd", YES);
		AddMethod(cfg, @selector(configurationWithPointSize:weight:scale:), (IMP)NSCfgPointSizeWeightScale, "@@:ddq", YES);
		AddMethod(cfg, @selector(configurationWithScale:), (IMP)UICfgScale, "@@:q", YES);
		AddMethod(cfg, @selector(configurationWithTextStyle:), (IMP)UICfgTextStyle, "@@:@", YES);
		AddMethod(cfg, @selector(configurationWithTextStyle:scale:), (IMP)UICfgTextStyle, "@@:@q", YES);
		AddMethod(cfg, @selector(configurationWithHierarchicalColor:), (IMP)UICfgColor, "@@:@", YES);
		AddMethod(cfg, @selector(configurationWithPaletteColors:), (IMP)UICfgPalette, "@@:@", YES);
		AddMethod(cfg, @selector(configurationPreferringMulticolor), (IMP)UICfgPlain, "@@:", YES);
		AddMethod(cfg, @selector(configurationPreferringMonochrome), (IMP)UICfgPlain, "@@:", YES);
		AddMethod(cfg, @selector(configurationByApplyingConfiguration:), (IMP)CfgApply, "@@:@", NO);
		AddMethod(ns, @selector(imageWithSystemSymbolName:accessibilityDescription:), (IMP)NSImageSymbolNamed, "@@:@@", YES);
		AddMethod(ns, @selector(imageWithSystemSymbolName:variableValue:accessibilityDescription:), (IMP)NSImageSymbolNamedVar, "@@:@d@", YES);
		AddMethod(ns, @selector(imageWithSymbolConfiguration:), (IMP)NSImageWithCfg, "@@:@", NO);
		AddMethod(ns, @selector(drawInRect:), (IMP)NSImageDrawInRect, "v@:{CGRect={CGPoint=dd}{CGSize=dd}}", NO);
	}
}

// Exported C entry point for tests and for owners who prefer calling it directly.
CGImageRef MacboxCreateSymbolImage(const char *name, CGFloat pointSize, int weight, int scale, CGFloat r, CGFloat g, CGFloat b, CGFloat a, int *mapped)
{
	BOOL m = NO;
	MBColor c = { r, g, b, a };
	CGImageRef img = RenderSymbol([NSString stringWithUTF8String:name], pointSize, weight, scale, c, &m);
	if (mapped) *mapped = m;
	return img;
}
// Exported: resolve a font name the way the swizzled lookup does (file path), for tests.
const char *MacboxResolveFontFile(const char *name)
{
	Class c = NSClassFromString(@"O2Font_freetype");
	NSString *f = c ? ((NSString * (*)(id, SEL, id))objc_msgSend)(c, @selector(filenameForPattern:), [NSString stringWithUTF8String:name]) : nil;
	return f ? [f UTF8String] : NULL;
}

// ---------------------------------------------------------------- install
__attribute__((constructor)) static void MacboxFontsInit(void)
{
	if (getenv("MACBOX_FONTS_DISABLE")) return;
	gTrace = getenv("MACBOX_FONTS_TRACE") != NULL;
	Class o2 = NSClassFromString(@"O2Font_freetype");
	// Only AppKit/UIKit processes: CoreText pulls Onyx2D into any process this dylib is inserted
	// into (e.g. a shell started with DYLD_INSERT_LIBRARIES), and those need nothing from us.
	if (o2 == Nil || (NSClassFromString(@"NSFont") == Nil && NSClassFromString(@"UIFont") == Nil)) return;
	Method already = class_getClassMethod(o2, @selector(filenameForPattern:));
	if (already && method_getImplementation(already) == (IMP)MacboxFilenameForPattern) return;   // loaded twice
	NSAutoreleasePool *pool = [[NSAutoreleasePool alloc] init];
	gRegistered = [[NSMutableArray alloc] init];
	gLock = [[NSLock alloc] init];
	Method m = class_getClassMethod(o2, @selector(filenameForPattern:));
	if (m) sOrigFilename = method_setImplementation(m, (IMP)MacboxFilenameForPattern);
	Class nsfont = NSClassFromString(@"NSFont");
	Method fm = nsfont ? class_getInstanceMethod(nsfont, @selector(familyName)) : NULL;
	if (fm) sOrigFamilyName = method_setImplementation(fm, (IMP)MacboxNSFontFamilyName);
	Method fw = nsfont ? class_getClassMethod(nsfont, @selector(fontWithName:size:)) : NULL;
	if (fw) sOrigFontWithName = method_setImplementation(fw, (IMP)MacboxFontWithName);
	Class uifont = NSClassFromString(@"UIFont");
	if (uifont) {
		AddMethod(uifont, @selector(familyName), (IMP)UIFontFamilyName, "@@:", NO);
		AddMethod(uifont, @selector(familyNames), (IMP)UIFontFamilyNames, "@@:", YES);
		AddMethod(uifont, @selector(fontNamesForFamilyName:), (IMP)UIFontNamesForFamily, "@@:@", YES);
	}
	if (!getenv("MACBOX_SYMBOLS_DISABLE")) InstallSymbols();
	TRACE("installed (filenameForPattern swizzle %s, UIKit %s)", m ? "on" : "MISSING", uifont ? "yes" : "no");
	[pool drain];
}
