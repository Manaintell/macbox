// MacboxUIKitNib.m - compiled INTO UIKit.framework by runtime/uikit/build-uikit.sh.
//
// UINib, UIStoryboard, -[UIViewController initWithNibName:bundle:] and Info.plist
// UIMainStoryboardFile for Darling's UIKit, which has none of them at 0f49f030.
//
// Reads the compiled NIBArchive container (what ibtool emits for iOS .nib files and inside
// .storyboardc bundles; layout in runtime/uikit/NIB.md, verified on compiled nibs shipped with
// macOS apps) through MBNibArchiveDecoder, an NSCoder that hands each archived object its own
// values, so classes with -initWithCoder: (NSView/UIView, user subclasses) decode as they would
// under UIKit's UINibDecoder. UIKit-level keys that Darling's NSView-based UIView does not read
// are applied afterwards (frame, subviews, colours, label text, button titles - the subset listed
// in NIB.md). Connections (UIRuntimeOutletConnection / UIRuntimeEventConnection) are made, proxies
// (UIProxyObject: File's Owner, external objects) are substituted, then -awakeFromNib is sent.
// Not supported: the legacy keyed-plist nib format, Auto Layout constraints, segues, outlet
// collections, localization tables, image/asset references. Set MACBOX_UIKIT_TRACE_NIB=1 for a
// decode trace.
#import <UIKit/UIKit.h>
#import <UIKit/UINib.h>
BOOL MBAppUsesScenes(void); // MacboxUIKitScene.m
#import <UIKit/UIEvent.h>
#import <AppKit/NSApplication.h>
#import <Foundation/Foundation.h>
#import <objc/runtime.h>
#import <objc/message.h>
#include <stdlib.h>
#include <stdio.h>
#include <string.h>

NSString *const UINibExternalObjects = @"UINibExternalObjects";

static BOOL MBNibTrace(void)
{
	static int on = -1;
	if (on < 0) on = getenv("MACBOX_UIKIT_TRACE_NIB") != NULL;
	return on;
}
#define NIBLOG(...) do { if (MBNibTrace()) fprintf(stderr, "[uikit-nib] " __VA_ARGS__); } while (0)

// ---------------------------------------------------------------------------------------------
// NIBArchive reader
typedef struct { uint32_t key; uint8_t type; uint64_t raw; double dbl; uint32_t dataOff, dataLen; } MBNibValue;
typedef struct { uint32_t cls, first, count; } MBNibObject;

@interface UIRuntimeOutletConnection : NSObject
@property (nonatomic, copy) NSString *label;
@property (nonatomic, strong) id source, destination;
@end
@implementation UIRuntimeOutletConnection
@end
@interface UIRuntimeEventConnection : UIRuntimeOutletConnection
@property (nonatomic) NSUInteger eventMask;
@end
@implementation UIRuntimeEventConnection
@end
@interface UIProxyObject : NSObject
@property (nonatomic, copy) NSString *proxiedObjectIdentifier;
@end
@implementation UIProxyObject
@end

@interface MBNibArchiveDecoder : NSCoder {
@public
	NSData *_data;
	const uint8_t *_b;
	NSUInteger _len;
	NSMutableArray<NSString *> *_keys, *_classes;
	MBNibValue *_values; uint32_t _nvalues;
	MBNibObject *_objects; uint32_t _nobjects;
	id __strong *_decoded;
	char *_state; // 0 new, 1 decoding, 2 done
	int32_t _current;
	id _owner;
	NSDictionary *_external;
	NSMutableArray *_all;
	NSMutableSet *_missingClasses;
}
- (instancetype)initWithData:(NSData *)data error:(NSString **)err;
- (id)objectAtIndex:(uint32_t)i;
@end

static BOOL MBReadVarint(const uint8_t *b, NSUInteger len, NSUInteger *o, uint32_t *out)
{
	uint64_t v = 0; int shift = 0;
	while (*o < len) {
		uint8_t c = b[(*o)++];
		v |= (uint64_t)(c & 0x7F) << shift;
		shift += 7;
		if (c & 0x80) { *out = (uint32_t)v; return YES; }
		if (shift > 35) return NO;
	}
	return NO;
}

@implementation MBNibArchiveDecoder

- (instancetype)initWithData:(NSData *)data error:(NSString **)err
{
	self = [super init];
	_data = data; _b = [data bytes]; _len = [data length];
#define FAIL(msg) do { if (err) *err = msg; return nil; } while (0)
	if (_len < 50 || memcmp(_b, "NIBArchive", 10) != 0) FAIL(@"not a NIBArchive (legacy keyed-plist nibs are not supported)");
	uint32_t h[8];
	memcpy(h, _b + 18, sizeof h);
	uint32_t nobj = h[0], oo = h[1], nk = h[2], ko = h[3], nv = h[4], vo = h[5], nc = h[6], co = h[7];
	if (oo > _len || ko > _len || vo > _len || co > _len) FAIL(@"bad NIBArchive header offsets");
	_keys = [NSMutableArray arrayWithCapacity:nk];
	NSUInteger o = ko;
	for (uint32_t i = 0; i < nk; i++) {
		uint32_t n; if (!MBReadVarint(_b, _len, &o, &n) || o + n > _len) FAIL(@"bad key table");
		[_keys addObject:[[NSString alloc] initWithBytes:_b + o length:n encoding:NSUTF8StringEncoding] ?: @""];
		o += n;
	}
	_classes = [NSMutableArray arrayWithCapacity:nc];
	o = co;
	for (uint32_t i = 0; i < nc; i++) {
		uint32_t n, extra;
		if (!MBReadVarint(_b, _len, &o, &n) || !MBReadVarint(_b, _len, &o, &extra)) FAIL(@"bad class table");
		o += 4 * (NSUInteger)extra;
		if (o + n > _len) FAIL(@"bad class name");
		NSUInteger l = n; while (l > 0 && _b[o + l - 1] == 0) l--;
		[_classes addObject:[[NSString alloc] initWithBytes:_b + o length:l encoding:NSUTF8StringEncoding] ?: @"NSObject"];
		o += n;
	}
	_nvalues = nv; _values = calloc(nv ? nv : 1, sizeof(MBNibValue));
	o = vo;
	for (uint32_t i = 0; i < nv; i++) {
		MBNibValue *v = &_values[i];
		if (!MBReadVarint(_b, _len, &o, &v->key) || o >= _len) FAIL(@"bad value");
		v->type = _b[o++];
		switch (v->type) {
		case 0: v->raw = (uint64_t)(int64_t)(int8_t)_b[o]; o += 1; break;
		case 1: { int16_t x; memcpy(&x, _b + o, 2); v->raw = (uint64_t)(int64_t)x; o += 2; break; }
		case 2: { int32_t x; memcpy(&x, _b + o, 4); v->raw = (uint64_t)(int64_t)x; o += 4; break; }
		case 3: { int64_t x; memcpy(&x, _b + o, 8); v->raw = (uint64_t)x; o += 8; break; }
		case 4: v->raw = 1; break;
		case 5: v->raw = 0; break;
		case 6: { float f; memcpy(&f, _b + o, 4); v->dbl = f; o += 4; break; }
		case 7: { double d; memcpy(&d, _b + o, 8); v->dbl = d; o += 8; break; }
		case 8: { uint32_t n; if (!MBReadVarint(_b, _len, &o, &n) || o + n > _len) FAIL(@"bad data value"); v->dataOff = (uint32_t)o; v->dataLen = n; o += n; break; }
		case 9: break;
		case 10: { uint32_t x; memcpy(&x, _b + o, 4); v->raw = x; o += 4; break; }
		default: FAIL(([NSString stringWithFormat:@"unknown value type %u", v->type]));
		}
		if (o > _len) FAIL(@"truncated values");
	}
	_nobjects = nobj; _objects = calloc(nobj ? nobj : 1, sizeof(MBNibObject));
	o = oo;
	for (uint32_t i = 0; i < nobj; i++) {
		MBNibObject *ob = &_objects[i];
		if (!MBReadVarint(_b, _len, &o, &ob->cls) || !MBReadVarint(_b, _len, &o, &ob->first) || !MBReadVarint(_b, _len, &o, &ob->count)) FAIL(@"bad object table");
		if (ob->cls >= nc || (uint64_t)ob->first + ob->count > nv) FAIL(@"object out of range");
	}
	_decoded = (id __strong *)calloc(nobj ? nobj : 1, sizeof(id));
	_state = calloc(nobj ? nobj : 1, 1);
	_current = 0;
	_all = [NSMutableArray array];
	_missingClasses = [NSMutableSet set];
#undef FAIL
	return self;
}

- (void)dealloc
{
	for (uint32_t i = 0; i < _nobjects; i++) _decoded[i] = nil;
	free(_decoded); free(_state); free(_values); free(_objects);
}

- (BOOL)allowsKeyedCoding { return YES; }
- (BOOL)requiresSecureCoding { return NO; }
- (NSInteger)versionForClassName:(NSString *)name { return 0; }

- (MBNibValue *)valueForKey:(NSString *)key inObject:(int32_t)idx
{
	if (idx < 0 || (uint32_t)idx >= _nobjects) return NULL;
	MBNibObject *ob = &_objects[idx];
	for (uint32_t i = ob->first + ob->count; i > ob->first; i--)
		if ([_keys[_values[i - 1].key] isEqualToString:key]) return &_values[i - 1];
	return NULL;
}
- (MBNibValue *)v:(NSString *)key { return [self valueForKey:key inObject:_current]; }

- (BOOL)containsValueForKey:(NSString *)key { return [self v:key] != NULL; }

static double MBNumber(MBNibValue *v)
{
	if (v == NULL) return 0;
	if (v->type == 6 || v->type == 7) return v->dbl;
	if (v->type <= 5) return (double)(int64_t)v->raw;
	return 0;
}

- (id)valueObject:(MBNibValue *)v
{
	if (v == NULL) return nil;
	switch (v->type) {
	case 8: return [NSData dataWithBytes:_b + v->dataOff length:v->dataLen];
	case 10: return [self objectAtIndex:(uint32_t)v->raw];
	case 9: return nil;
	case 4: case 5: return @(v->raw != 0);
	case 6: case 7: return @(v->dbl);
	default: return @((long long)v->raw);
	}
}

- (id)decodeObjectForKey:(NSString *)key { return [self valueObject:[self v:key]]; }
- (id)decodeObjectOfClass:(Class)cls forKey:(NSString *)key { return [self decodeObjectForKey:key]; }
- (id)decodeObjectOfClasses:(NSSet *)classes forKey:(NSString *)key { return [self decodeObjectForKey:key]; }
- (BOOL)decodeBoolForKey:(NSString *)key { return MBNumber([self v:key]) != 0; }
- (int)decodeIntForKey:(NSString *)key { return (int)MBNumber([self v:key]); }
- (int32_t)decodeInt32ForKey:(NSString *)key { return (int32_t)MBNumber([self v:key]); }
- (int64_t)decodeInt64ForKey:(NSString *)key { return (int64_t)MBNumber([self v:key]); }
- (NSInteger)decodeIntegerForKey:(NSString *)key { return (NSInteger)MBNumber([self v:key]); }
- (float)decodeFloatForKey:(NSString *)key { return (float)MBNumber([self v:key]); }
- (double)decodeDoubleForKey:(NSString *)key { return MBNumber([self v:key]); }
- (const uint8_t *)decodeBytesForKey:(NSString *)key returnedLength:(NSUInteger *)len
{
	MBNibValue *v = [self v:key];
	if (v == NULL || v->type != 8) { if (len) *len = 0; return NULL; }
	if (len) *len = v->dataLen;
	return _b + v->dataOff;
}

static NSString *MBString(id o)
{
	if ([o isKindOfClass:[NSString class]]) return o;
	if ([o isKindOfClass:[NSData class]]) return [[NSString alloc] initWithData:o encoding:NSUTF8StringEncoding];
	if ([o isKindOfClass:[NSValue class]] && !strcmp([o objCType], @encode(NSRect))) return NSStringFromRect([o rectValue]);
	return nil;
}
- (NSRect)decodeRectForKey:(NSString *)key
{
	id o = [self decodeObjectForKey:key];
	if ([o isKindOfClass:[NSValue class]] && !strcmp([o objCType], @encode(NSRect))) return [o rectValue];
	NSString *s = MBString(o); return s ? NSRectFromString(s) : NSZeroRect;
}
- (NSPoint)decodePointForKey:(NSString *)key
{
	id o = [self decodeObjectForKey:key];
	if ([o isKindOfClass:[NSValue class]] && !strcmp([o objCType], @encode(NSPoint))) return [o pointValue];
	NSString *s = MBString(o); return s ? NSPointFromString(s) : NSZeroPoint;
}
- (NSSize)decodeSizeForKey:(NSString *)key
{
	id o = [self decodeObjectForKey:key];
	if ([o isKindOfClass:[NSValue class]] && !strcmp([o objCType], @encode(NSSize))) return [o sizeValue];
	NSString *s = MBString(o); return s ? NSSizeFromString(s) : NSZeroSize;
}
- (CGRect)decodeCGRectForKey:(NSString *)key { return [self decodeRectForKey:key]; }
- (CGPoint)decodeCGPointForKey:(NSString *)key { return [self decodePointForKey:key]; }
- (CGSize)decodeCGSizeForKey:(NSString *)key { return [self decodeSizeForKey:key]; }

// Elements of an archived collection: every value keyed UINibEncoderEmptyKey (or NS.objects).
- (NSMutableArray *)elementsOf:(int32_t)idx
{
	NSMutableArray *a = [NSMutableArray array];
	MBNibObject *ob = &_objects[idx];
	for (uint32_t i = ob->first; i < ob->first + ob->count; i++) {
		NSString *k = _keys[_values[i].key];
		if ([k isEqualToString:@"UINibEncoderEmptyKey"] || [k isEqualToString:@"NS.objects"]) {
			id e = [self valueObject:&_values[i]];
			[a addObject:e ?: [NSNull null]];
		}
	}
	return a;
}

// Builtin value classes
- (id)decodeBuiltin:(NSString *)cn index:(int32_t)idx handled:(BOOL *)handled
{
	*handled = YES;
	if ([cn isEqualToString:@"NSString"] || [cn isEqualToString:@"NSMutableString"] || [cn isEqualToString:@"NSLocalizableString"]) {
		MBNibValue *v = [self valueForKey:@"NS.bytes" inObject:idx];
		NSString *s = v && v->type == 8 ? [[NSString alloc] initWithBytes:_b + v->dataOff length:v->dataLen encoding:NSUTF8StringEncoding] : @"";
		return [cn isEqualToString:@"NSMutableString"] ? [s mutableCopy] : s;
	}
	if ([cn isEqualToString:@"NSArray"] || [cn isEqualToString:@"NSMutableArray"]) {
		NSMutableArray *a = [self elementsOf:idx];
		return [cn isEqualToString:@"NSArray"] ? [a copy] : a;
	}
	if ([cn isEqualToString:@"NSSet"] || [cn isEqualToString:@"NSMutableSet"]) return [NSMutableSet setWithArray:[self elementsOf:idx]];
	if ([cn isEqualToString:@"NSDictionary"] || [cn isEqualToString:@"NSMutableDictionary"]) {
		// keys and values alternate (macbox encoding; see NIB.md)
		NSMutableArray *e = [self elementsOf:idx];
		NSMutableDictionary *d = [NSMutableDictionary dictionary];
		for (NSUInteger i = 0; i + 1 < [e count]; i += 2) d[e[i]] = e[i + 1];
		return d;
	}
	if ([cn isEqualToString:@"NSNumber"]) {
		MBNibValue *v = [self valueForKey:@"NS.intval" inObject:idx] ?: [self valueForKey:@"NS.dblval" inObject:idx] ?: [self valueForKey:@"NS.boolval" inObject:idx];
		if (v == NULL) return @0;
		if (v->type == 6 || v->type == 7) return @(v->dbl);
		if (v->type == 4 || v->type == 5) return @(v->raw != 0);
		return @((long long)v->raw);
	}
	if ([cn isEqualToString:@"NSValue"]) {
		int32_t saved = _current; _current = idx;
		int special = [self decodeIntForKey:@"NS.special"];
		id r = nil;
		if (special == 1) r = [NSValue valueWithPoint:[self decodePointForKey:@"NS.pointval"]];
		else if (special == 2) r = [NSValue valueWithSize:[self decodeSizeForKey:@"NS.sizeval"]];
		else if (special == 3) r = [NSValue valueWithRect:[self decodeRectForKey:@"NS.rectval"]];
		_current = saved;
		return r;
	}
	if ([cn isEqualToString:@"NSData"] || [cn isEqualToString:@"NSMutableData"]) {
		MBNibValue *v = [self valueForKey:@"NS.bytes" inObject:idx];
		return v && v->type == 8 ? [NSData dataWithBytes:_b + v->dataOff length:v->dataLen] : [NSData data];
	}
	if ([cn isEqualToString:@"NSNull"]) return [NSNull null];
	if ([cn isEqualToString:@"UIColor"]) {
		int32_t saved = _current; _current = idx;
		UIColor *c;
		if ([self containsValueForKey:@"UIWhite"]) c = [UIColor colorWithWhite:[self decodeDoubleForKey:@"UIWhite"] alpha:[self containsValueForKey:@"UIAlpha"] ? [self decodeDoubleForKey:@"UIAlpha"] : 1];
		else c = [UIColor colorWithRed:[self decodeDoubleForKey:@"UIRed"] green:[self decodeDoubleForKey:@"UIGreen"] blue:[self decodeDoubleForKey:@"UIBlue"]
		                         alpha:[self containsValueForKey:@"UIAlpha"] ? [self decodeDoubleForKey:@"UIAlpha"] : 1];
		_current = saved;
		return c;
	}
	if ([cn isEqualToString:@"UIFont"]) {
		int32_t saved = _current; _current = idx;
		CGFloat size = [self containsValueForKey:@"UIFontPointSize"] ? [self decodeDoubleForKey:@"UIFontPointSize"] : 17;
		NSString *name = MBString([self decodeObjectForKey:@"UIFontName"]);
		BOOL bold = ([self decodeIntegerForKey:@"UIFontTraits"] & 2) != 0;
		UIFont *f = nil;
		if (name != nil && ![self decodeBoolForKey:@"UISystemFont"]) f = [UIFont fontWithName:name size:size];
		if (f == nil) f = bold ? [UIFont boldSystemFontOfSize:size] : [UIFont systemFontOfSize:size];
		_current = saved;
		return f;
	}
	if ([cn isEqualToString:@"UIProxyObject"]) {
		UIProxyObject *p = [[UIProxyObject alloc] init];
		p.proxiedObjectIdentifier = MBString([self valueObject:[self valueForKey:@"UIProxiedObjectIdentifier" inObject:idx]]);
		if ([p.proxiedObjectIdentifier isEqualToString:@"IBFilesOwner"]) return _owner ?: (id)p;
		id ext = _external[p.proxiedObjectIdentifier];
		return ext ?: p;
	}
	if ([cn isEqualToString:@"UIRuntimeOutletConnection"] || [cn isEqualToString:@"UIRuntimeEventConnection"]) {
		BOOL event = [cn isEqualToString:@"UIRuntimeEventConnection"];
		UIRuntimeOutletConnection *c = event ? [[UIRuntimeEventConnection alloc] init] : [[UIRuntimeOutletConnection alloc] init];
		_decoded[idx] = c; // allow cycles through source/destination
		c.label = MBString([self valueObject:[self valueForKey:@"UILabel" inObject:idx]]);
		c.source = [self valueObject:[self valueForKey:@"UISource" inObject:idx]];
		c.destination = [self valueObject:[self valueForKey:@"UIDestination" inObject:idx]];
		if (event) ((UIRuntimeEventConnection *)c).eventMask = (NSUInteger)MBNumber([self valueForKey:@"UIEventMask" inObject:idx]);
		return c;
	}
	*handled = NO;
	return nil;
}

static char kNibNameKey, kNibBundleKey, kStoryboardKey, kStoryboardDirKey;

// UIKit keys that Darling's NSView-based UIView does not decode itself.
- (void)applyUIKitKeys:(id)obj index:(int32_t)idx
{
	int32_t saved = _current; _current = idx;
	if ([obj isKindOfClass:[UIView class]]) {
		UIView *v = obj;
		if ([self containsValueForKey:@"UIBounds"] || [self containsValueForKey:@"UICenter"]) {
			CGRect b = [self decodeRectForKey:@"UIBounds"];
			CGPoint c = [self decodePointForKey:@"UICenter"];
			[v setFrame:CGRectMake(c.x - b.size.width / 2, c.y - b.size.height / 2, b.size.width, b.size.height)];
		} else if ([self containsValueForKey:@"UIFrame"]) {
			[v setFrame:[self decodeRectForKey:@"UIFrame"]];
		}
		UIColor *bg = [self decodeObjectForKey:@"UIBackgroundColor"];
		if ([bg isKindOfClass:[UIColor class]]) v.backgroundColor = bg;
		if ([self containsValueForKey:@"UITag"]) v.tag = [self decodeIntegerForKey:@"UITag"];
		if ([self decodeBoolForKey:@"UIHidden"]) [v setHidden:YES];
		if ([self containsValueForKey:@"UIAlpha"]) v.alpha = [self decodeDoubleForKey:@"UIAlpha"];
		if ([self containsValueForKey:@"UIClipsToBounds"]) v.clipsToBounds = [self decodeBoolForKey:@"UIClipsToBounds"];
		if ([self containsValueForKey:@"UIUserInteractionDisabled"]) v.userInteractionEnabled = ![self decodeBoolForKey:@"UIUserInteractionDisabled"];
		if ([obj isKindOfClass:[UILabel class]]) {
			UILabel *l = obj;
			NSString *t = MBString([self decodeObjectForKey:@"UIText"]); if (t) l.text = t;
			UIColor *tc = [self decodeObjectForKey:@"UITextColor"]; if ([tc isKindOfClass:[UIColor class]]) l.textColor = tc;
			UIFont *f = [self decodeObjectForKey:@"UIFont"]; if ([f isKindOfClass:[UIFont class]]) l.font = f;
			if ([self containsValueForKey:@"UITextAlignment"]) l.textAlignment = [self decodeIntegerForKey:@"UITextAlignment"];
		}
		if ([obj isKindOfClass:[UIButton class]]) {
			// UIButtonStatefulContent: { state (NSNumber) : UIButtonContent { UITitle, UITitleColor } }
			NSDictionary *sc = [self decodeObjectForKey:@"UIButtonStatefulContent"];
			if ([sc isKindOfClass:[NSDictionary class]])
				for (NSNumber *state in sc) {
					id content = sc[state];
					if ([content isKindOfClass:[NSDictionary class]]) {
						NSString *t = MBString(content[@"UITitle"]); UIColor *tc = content[@"UITitleColor"];
						if (t) [(UIButton *)obj setTitle:t forState:[state unsignedIntegerValue]];
						if ([tc isKindOfClass:[UIColor class]]) [(UIButton *)obj setTitleColor:tc forState:[state unsignedIntegerValue]];
					}
				}
		}
		NSArray *subs = [self decodeObjectForKey:@"UISubviews"];
		if ([subs isKindOfClass:[NSArray class]])
			for (id s in subs) if ([s isKindOfClass:[NSView class]] && [s superview] != v) [v addSubview:s];
	} else if ([obj isKindOfClass:[UIViewController class]]) {
		UIViewController *vc = obj;
		NSString *title = MBString([self decodeObjectForKey:@"UITitle"]); if (title) vc.title = title;
		NSString *nib = MBString([self decodeObjectForKey:@"UINibName"]);
		if (nib) objc_setAssociatedObject(vc, &kNibNameKey, nib, OBJC_ASSOCIATION_COPY_NONATOMIC);
		UIView *view = [self decodeObjectForKey:@"UIView"];
		if ([view isKindOfClass:[UIView class]]) [vc setView:view];
		NSString *sid = MBString([self decodeObjectForKey:@"UIStoryboardIdentifier"]);
		if (sid) objc_setAssociatedObject(vc, "macbox.storyboardIdentifier", sid, OBJC_ASSOCIATION_COPY_NONATOMIC);
	}
	_current = saved;
}

- (id)objectAtIndex:(uint32_t)i
{
	if (i >= _nobjects) return nil;
	if (_state[i] == 2 || _state[i] == 1) return _decoded[i];
	_state[i] = 1;
	NSString *cn = _classes[_objects[i].cls];
	BOOL handled = NO;
	id obj = [self decodeBuiltin:cn index:(int32_t)i handled:&handled];
	if (!handled) {
		Class cls = NSClassFromString(cn);
		if (cls == Nil) {
			if (![_missingClasses containsObject:cn]) fprintf(stderr, "[uikit-nib] class %s is not available; object %u decodes as nil\n", [cn UTF8String], i);
			[_missingClasses addObject:cn];
		} else {
			int32_t saved = _current; _current = (int32_t)i;
			if ([cls instancesRespondToSelector:@selector(initWithCoder:)] && ![cls isSubclassOfClass:[UIViewController class]]) {
				@try { obj = [[cls alloc] initWithCoder:self]; }
				@catch (NSException *e) { fprintf(stderr, "[uikit-nib] -[%s initWithCoder:] raised %s; using -init\n", [cn UTF8String], [[e reason] UTF8String]); obj = nil; }
				if (obj == nil && [cls isSubclassOfClass:[UIView class]]) obj = [[cls alloc] initWithFrame:CGRectZero];
			} else if ([cls instancesRespondToSelector:@selector(initWithCoder:)]) {
				obj = [[cls alloc] initWithCoder:self];
			} else {
				obj = [[cls alloc] init];
			}
			_decoded[i] = obj;
			_current = saved;
			if (obj != nil) [self applyUIKitKeys:obj index:(int32_t)i];
			if (obj != nil) [_all addObject:obj];
		}
	}
	NIBLOG("object %u %s -> %s\n", i, [cn UTF8String], obj ? object_getClassName(obj) : "nil");
	_decoded[i] = obj;
	_state[i] = 2;
	return obj;
}
@end

// ---------------------------------------------------------------------------------------------
@implementation UINib {
	NSData *_data;
	NSBundle *_bundle;
	NSString *_name;
}

// A compiled nib is a file, or a directory holding runtime.nib / objects-*.nib variants.
static NSString *MBResolveNib(NSString *p)
{
	NSFileManager *fm = [NSFileManager defaultManager];
	for (NSString *c in @[p, [p stringByAppendingPathExtension:@"nib"]]) {
		BOOL dir = NO;
		if (![fm fileExistsAtPath:c isDirectory:&dir]) continue;
		if (!dir) return c;
		NSString *rt = [c stringByAppendingPathComponent:@"runtime.nib"];
		if ([fm fileExistsAtPath:rt]) return rt;
		for (NSString *f in [fm contentsOfDirectoryAtPath:c error:NULL]) if ([f hasSuffix:@".nib"]) return [c stringByAppendingPathComponent:f];
	}
	return nil;
}

static NSString *MBNibPath(NSString *name, NSBundle *bundle)
{
	if ([name hasPrefix:@"/"]) return MBResolveNib(name);
	NSBundle *b = bundle ?: [NSBundle mainBundle];
	NSMutableArray *dirs = [NSMutableArray array];
	if ([b resourcePath]) [dirs addObject:[b resourcePath]];
	if ([b bundlePath]) { [dirs addObject:[b bundlePath]]; [dirs addObject:[[b bundlePath] stringByAppendingPathComponent:@"Base.lproj"]]; }
	NSString *exe = [[b executablePath] stringByDeletingLastPathComponent]; if (exe) [dirs addObject:exe];
	for (NSString *d in dirs) {
		NSString *r = MBResolveNib([d stringByAppendingPathComponent:name]);
		if (r) return r;
	}
	return nil;
}

+ (UINib *)nibWithNibName:(NSString *)name bundle:(NSBundle *)bundle
{
	NSString *path = MBNibPath(name, bundle);
	NSData *d = path ? [NSData dataWithContentsOfFile:path] : nil;
	if (d == nil) {
		fprintf(stderr, "[uikit-nib] nib '%s' not found\n", [name UTF8String]);
		return nil;
	}
	UINib *n = [self nibWithData:d bundle:bundle];
	n->_name = name;
	return n;
}

+ (UINib *)nibWithData:(NSData *)data bundle:(NSBundle *)bundle
{
	UINib *n = [[self alloc] init];
	n->_data = data; n->_bundle = bundle;
	return n;
}

- (NSArray *)instantiateWithOwner:(id)owner options:(NSDictionary *)options
{
	NSString *err = nil;
	MBNibArchiveDecoder *dec = [[MBNibArchiveDecoder alloc] initWithData:_data error:&err];
	if (dec == nil) {
		[NSException raise:NSInvalidArgumentException format:@"UINib %@: %@", _name ?: @"(data)", err];
		return nil;
	}
	dec->_owner = owner;
	dec->_external = options[UINibExternalObjects];
	int32_t root = 0;
	dec->_current = root;
	NSArray *top = [dec decodeObjectForKey:@"UINibTopLevelObjectsKey"];
	NSArray *connections = [dec decodeObjectForKey:@"UINibConnectionsKey"];
	dec->_current = root;
	NSArray *visible = [dec decodeObjectForKey:@"UINibVisibleWindowsKey"];
	for (UIRuntimeOutletConnection *c in connections) {
		if (![c isKindOfClass:[UIRuntimeOutletConnection class]]) continue;
		id src = c.source, dst = c.destination;
		if ([src isKindOfClass:[UIProxyObject class]] || [dst isKindOfClass:[UIProxyObject class]] || c.label == nil) continue;
		if ([c isKindOfClass:[UIRuntimeEventConnection class]]) {
			if ([src isKindOfClass:[UIControl class]])
				[(UIControl *)src addTarget:dst action:NSSelectorFromString(c.label) forControlEvents:((UIRuntimeEventConnection *)c).eventMask];
			NIBLOG("action %s -> %s %s\n", object_getClassName(src), object_getClassName(dst), [c.label UTF8String]);
		} else {
			@try { [src setValue:dst forKey:c.label]; NIBLOG("outlet %s.%s = %s\n", object_getClassName(src), [c.label UTF8String], object_getClassName(dst)); }
			@catch (NSException *e) { fprintf(stderr, "[uikit-nib] outlet %s.%s: %s\n", object_getClassName(src), [c.label UTF8String], [[e reason] UTF8String]); }
		}
	}
	for (id o in dec->_all) if ([o respondsToSelector:@selector(awakeFromNib)]) [o awakeFromNib];
	for (id w in visible) if ([w respondsToSelector:@selector(makeKeyAndVisible)]) [w makeKeyAndVisible];
	NSMutableArray *result = [NSMutableArray array];
	for (id o in top) if (o != owner && ![o isKindOfClass:[UIProxyObject class]] && o != (id)[NSNull null]) [result addObject:o];
	return result;
}
@end

@implementation NSBundle (UINibLoadingAdditions)
- (NSArray *)loadNibNamed:(NSString *)name owner:(id)owner options:(NSDictionary *)options
{
	return [[UINib nibWithNibName:name bundle:self] instantiateWithOwner:owner options:options];
}
@end

// ---------------------------------------------------------------------------------------------
static IMP sOriginalLoadView;

static void MBLoadView(UIViewController *self, SEL _cmd)
{
	NSString *nib = objc_getAssociatedObject(self, &kNibNameKey);
	if (nib != nil) {
		NSString *dir = objc_getAssociatedObject(self, &kStoryboardDirKey);
		UINib *n = dir ? [UINib nibWithData:[NSData dataWithContentsOfFile:MBNibPath([dir stringByAppendingPathComponent:nib], nil)] bundle:nil]
		               : [UINib nibWithNibName:nib bundle:objc_getAssociatedObject(self, &kNibBundleKey)];
		[n instantiateWithOwner:self options:nil];
		if ([self isViewLoaded]) return;
		fprintf(stderr, "[uikit-nib] nib %s did not connect the view outlet of %s\n", [nib UTF8String], object_getClassName(self));
	}
	((void (*)(id, SEL))sOriginalLoadView)(self, _cmd);
	// UIKit's default view has the main screen's bounds (upstream makes it CGRectZero), so a
	// -viewDidLoad that sizes subviews from self.view.bounds gets the screen size, as on iOS.
	Ivar iv = class_getInstanceVariable([UIViewController class], "_view");
	UIView *v = iv ? object_getIvar(self, iv) : nil;
	if (v && NSIsEmptyRect([v frame])) [v setFrame:[[UIScreen mainScreen] bounds]];
}

@implementation UIViewController (MacboxNib)
+ (void)load
{
	Method m = class_getInstanceMethod([UIViewController class], @selector(loadView));
	if (m) sOriginalLoadView = method_setImplementation(m, (IMP)MBLoadView);
	if (!class_getInstanceMethod([NSObject class], @selector(awakeFromNib)))
		class_addMethod([NSObject class], @selector(awakeFromNib), imp_implementationWithBlock(^(id s) {}), "v@:");
}
- (instancetype)initWithNibName:(NSString *)nibName bundle:(NSBundle *)bundle
{
	self = [self init];
	if (self != nil) {
		if (nibName == nil) {
			// UIKit: a nil name looks for a nib named after the class
			NSString *cn = NSStringFromClass([self class]);
			if (MBNibPath(cn, bundle) != nil) nibName = cn;
		}
		if (nibName) objc_setAssociatedObject(self, &kNibNameKey, nibName, OBJC_ASSOCIATION_COPY_NONATOMIC);
		if (bundle) objc_setAssociatedObject(self, &kNibBundleKey, bundle, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
	}
	return self;
}
- (NSString *)nibName { return objc_getAssociatedObject(self, &kNibNameKey); }
- (NSBundle *)nibBundle { return objc_getAssociatedObject(self, &kNibBundleKey); }
- (UIStoryboard *)storyboard { return objc_getAssociatedObject(self, &kStoryboardKey); }
- (BOOL)isViewLoaded
{
	Ivar iv = class_getInstanceVariable([UIViewController class], "_view");
	return iv && object_getIvar(self, iv) != nil;
}
- (void)setView:(UIView *)view
{
	Ivar iv = class_getInstanceVariable([UIViewController class], "_view");
	if (iv) object_setIvarWithStrongDefault(self, iv, view);
}
@end

// ---------------------------------------------------------------------------------------------
@implementation UIStoryboard {
	NSString *_dir;
	NSDictionary *_info;
	NSBundle *_bundle;
}

+ (UIStoryboard *)storyboardWithName:(NSString *)name bundle:(NSBundle *)bundle
{
	NSBundle *b = bundle ?: [NSBundle mainBundle];
	NSFileManager *fm = [NSFileManager defaultManager];
	NSString *file = [name hasSuffix:@".storyboardc"] ? name : [name stringByAppendingPathExtension:@"storyboardc"];
	NSMutableArray *dirs = [NSMutableArray array];
	if ([name hasPrefix:@"/"]) [dirs addObject:@""];
	if ([b resourcePath]) [dirs addObject:[b resourcePath]];
	if ([b bundlePath]) { [dirs addObject:[b bundlePath]]; [dirs addObject:[[b bundlePath] stringByAppendingPathComponent:@"Base.lproj"]]; }
	NSString *found = nil;
	for (NSString *d in dirs) {
		NSString *p = [d length] ? [d stringByAppendingPathComponent:file] : file;
		if ([fm fileExistsAtPath:[p stringByAppendingPathComponent:@"Info.plist"]]) { found = p; break; }
	}
	if (found == nil) {
		[NSException raise:NSInvalidArgumentException format:@"Could not find a storyboard named '%@' in bundle %@", name, [b bundlePath]];
		return nil;
	}
	UIStoryboard *s = [[self alloc] init];
	s->_dir = found; s->_bundle = b;
	s->_info = [NSDictionary dictionaryWithContentsOfFile:[found stringByAppendingPathComponent:@"Info.plist"]];
	return s;
}

- (id)instantiateViewControllerWithIdentifier:(NSString *)identifier
{
	NSString *nibName = _info[@"UIViewControllerIdentifiersToNibNames"][identifier];
	if (nibName == nil) {
		[NSException raise:NSInvalidArgumentException format:@"Storyboard (%@) doesn't contain a view controller with identifier '%@'", _dir, identifier];
		return nil;
	}
	NSString *path = MBNibPath([_dir stringByAppendingPathComponent:nibName], nil);
	NSArray *top = [[UINib nibWithData:[NSData dataWithContentsOfFile:path] bundle:_bundle] instantiateWithOwner:self options:nil];
	for (id o in top) {
		if ([o isKindOfClass:[UIViewController class]]) {
			objc_setAssociatedObject(o, &kStoryboardKey, self, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
			objc_setAssociatedObject(o, &kStoryboardDirKey, _dir, OBJC_ASSOCIATION_COPY_NONATOMIC);
			return o;
		}
	}
	return nil;
}

- (id)instantiateInitialViewController
{
	NSString *entry = _info[@"UIStoryboardDesignatedEntryPointIdentifier"];
	return entry ? [self instantiateViewControllerWithIdentifier:entry] : nil;
}
@end

// ---------------------------------------------------------------------------------------------
// Info.plist UIMainStoryboardFile: build the window from the storyboard before the delegate's
// -application:didFinishLaunchingWithOptions:, show it after (UIKit's order).
@interface MacboxMainStoryboard : NSObject
@end
@implementation MacboxMainStoryboard
static UIWindow *sStoryboardWindow;
+ (void)load
{
	NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
	[nc addObserver:self selector:@selector(willFinish:) name:NSApplicationWillFinishLaunchingNotification object:nil];
	[nc addObserver:self selector:@selector(didFinish:) name:NSApplicationDidFinishLaunchingNotification object:nil];
}
+ (void)willFinish:(NSNotification *)n
{
	NSString *name = [[NSBundle mainBundle] objectForInfoDictionaryKey:@"UIMainStoryboardFile"];
	if (name == nil || MBAppUsesScenes()) return; // a scene app loads UISceneStoryboardFile instead
	id delegate = [[UIApplication sharedApplication] delegate];
	if ([delegate respondsToSelector:@selector(window)] && [delegate performSelector:@selector(window)] != nil) return;
	UIViewController *vc = [[UIStoryboard storyboardWithName:name bundle:nil] instantiateInitialViewController];
	if (vc == nil) return;
	CGRect frame = [[UIScreen mainScreen] bounds]; // the window covers the screen, whatever size the scene was designed at
	UIWindow *w = [[UIWindow alloc] initWithFrame:CGRectMake(0, 0, frame.size.width, frame.size.height)];
	w.rootViewController = vc;
	sStoryboardWindow = w;
	if ([delegate respondsToSelector:@selector(setWindow:)]) [delegate performSelector:@selector(setWindow:) withObject:w];
	NIBLOG("main storyboard %s: window %.0fx%.0f, root %s\n", [name UTF8String], frame.size.width, frame.size.height, object_getClassName(vc));
}
+ (void)didFinish:(NSNotification *)n
{
	if (sStoryboardWindow != nil) [sStoryboardWindow makeKeyAndVisible];
}
@end
