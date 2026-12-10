// ConstantLiterals.m - clean-room NSConstantArray / NSConstantDictionary / NSConstant*Number
// classes for Darling (macbox research/real-apps). Written by macbox; no Apple or third-party
// source is used.
//
// Why: since macOS 11 deployment targets, clang emits ObjC literals (@[...], @{...}, @42, @1.5)
// as static, compile-time objects whose isa is one of these classes, bound by name from
// CoreFoundation (arrays, dictionaries) and Foundation (numbers). Darling's frameworks do not
// define them, so dyld refuses every such binary ("Symbol not found: _OBJC_CLASS_$_NSConstantArray").
//
// Object layouts, read from the __objc_*obj sections of binaries built with Apple clang 21:
//   NSConstantArray            { isa; uint64 count; id *objects }
//   NSConstantDictionary       { isa; uint64 options; uint64 count; id *keys; id *objects }
//   NSConstantIntegerNumber    { isa; const char *objCType; int64 value }
//   NSConstantFloatNumber      { isa; float value }
//   NSConstantDoubleNumber     { isa; double value }
// The objects live in the app's read-only data, so they are immortal: retain/release are no-ops.
// Fields are read through raw offsets, so the result does not depend on the superclass ivar layout.
// Built twice: with -DREALAPPS_CF for the CoreFoundation shim (array, dictionary) and with
// -DREALAPPS_FOUNDATION for the Foundation shim (numbers). Compile with -fno-objc-arc.
// The CF part must not reference any symbol of CoreFoundation itself (it *is* CoreFoundation's
// install name), so it reaches other classes with objc_getClass and builds no @"" literals.
#import <Foundation/Foundation.h>
#import <objc/runtime.h>
#define CLS(name) ((Class)objc_getClass(#name))

#define FIELD(type, obj, index) (((type *)(void *)(obj))[(index)])

#define IMMORTAL                                                     \
    -(id)retain { return self; }                                     \
    -(oneway void)release {}                                         \
    -(id)autorelease { return self; }                                \
    -(NSUInteger)retainCount { return NSUIntegerMax; }               \
    -(void)dealloc { if (0) [super dealloc]; }                       \
    -(id)copyWithZone:(NSZone *)z { return self; }

#ifdef REALAPPS_CF
__attribute__((visibility("default")))
@interface NSConstantArray : NSArray
@end
@implementation NSConstantArray
IMMORTAL
- (NSUInteger)count { return (NSUInteger)FIELD(uint64_t, self, 1); }
- (id)objectAtIndex:(NSUInteger)i {
    if (i >= [self count]) {
        id reason = [CLS(NSString) stringWithUTF8String:"-[NSConstantArray objectAtIndex:]: index beyond bounds"];
        id name = [CLS(NSString) stringWithUTF8String:"NSRangeException"];
        [[CLS(NSException) exceptionWithName:name reason:reason userInfo:nil] raise];
    }
    return FIELD(id *, self, 2)[i];
}
- (id)mutableCopyWithZone:(NSZone *)z { return [[CLS(NSMutableArray) allocWithZone:z] initWithObjects:FIELD(id *, self, 2) count:[self count]]; }
@end

__attribute__((visibility("default")))
@interface NSConstantDictionary : NSDictionary
@end
@implementation NSConstantDictionary
IMMORTAL
- (NSUInteger)count { return (NSUInteger)FIELD(uint64_t, self, 2); }
- (id)objectForKey:(id)key {
    if (!key) return nil;
    NSUInteger n = [self count];
    id *keys = FIELD(id *, self, 3), *objs = FIELD(id *, self, 4);
    for (NSUInteger i = 0; i < n; i++)
        if (keys[i] == key || [keys[i] isEqual:key]) return objs[i];
    return nil;
}
- (NSEnumerator *)keyEnumerator {
    return [[CLS(NSArray) arrayWithObjects:FIELD(id *, self, 3) count:[self count]] objectEnumerator];
}
- (id)mutableCopyWithZone:(NSZone *)z {
    return [[CLS(NSMutableDictionary) allocWithZone:z] initWithObjects:FIELD(id *, self, 4) forKeys:FIELD(id *, self, 3) count:[self count]];
}
@end
#endif

#ifdef REALAPPS_FOUNDATION
// Equality, hashing and ordering go through an ordinary NSNumber with the same value, so a
// constant number compares equal to a CFNumber-backed one (e.g. a value decoded from JSON).
#define REALNUMBER_FORWARDS                                                                  \
    -(BOOL)isEqual:(id)o { return o == self || [[self _macboxRealNumber] isEqual:unwrapNumber(o)]; } \
    -(BOOL)isEqualToNumber:(NSNumber *)o { return [[self _macboxRealNumber] isEqual:unwrapNumber(o)]; } \
    -(NSUInteger)hash { return [[self _macboxRealNumber] hash]; }                             \
    -(NSComparisonResult)compare:(NSNumber *)o { return [[self _macboxRealNumber] compare:unwrapNumber(o)]; }

static id unwrapNumber(id o) {
    return [o respondsToSelector:@selector(_macboxRealNumber)] ? [o performSelector:@selector(_macboxRealNumber)] : o;
}

// The reverse direction: Darling's CFNumber-backed NSNumber compares with CFEqual/CFNumberCompare,
// which expect a CFNumber argument. Wrap those methods so a constant-number argument is first
// replaced by an ordinary NSNumber.
static IMP origIsEqual[4], origIsEqualToNumber[4], origCompare[4];
static Class wrapped[4];
static int slotFor(id self) {  // most-derived wrapped class first
    int best = -1;
    for (Class c = object_getClass(self); c && best < 0; c = class_getSuperclass(c))
        for (int i = 0; i < 4; i++) if (wrapped[i] == c) { best = i; break; }
    return best;
}
static BOOL wIsEqual(id self, SEL _cmd, id o) { int i = slotFor(self); return ((BOOL(*)(id, SEL, id))origIsEqual[i])(self, _cmd, unwrapNumber(o)); }
static BOOL wIsEqualToNumber(id self, SEL _cmd, id o) { int i = slotFor(self); return ((BOOL(*)(id, SEL, id))origIsEqualToNumber[i])(self, _cmd, unwrapNumber(o)); }
static NSComparisonResult wCompare(id self, SEL _cmd, id o) { int i = slotFor(self); return ((NSComparisonResult(*)(id, SEL, id))origCompare[i])(self, _cmd, unwrapNumber(o)); }

__attribute__((constructor)) static void macboxWrapNumberEquality(void) {
    const char *names[] = {"__NSCFNumber", "NSCFNumber", "__NSCFBoolean", "NSCFBoolean"};
    int n = 0;
    for (int k = 0; k < 4 && n < 4; k++) {
        Class c = objc_getClass(names[k]);
        if (!c) continue;
        Method m1 = class_getInstanceMethod(c, @selector(isEqual:));
        Method m2 = class_getInstanceMethod(c, @selector(isEqualToNumber:));
        Method m3 = class_getInstanceMethod(c, @selector(compare:));
        if (!m1 || !m2 || !m3) continue;
        wrapped[n] = c;
        origIsEqual[n] = method_getImplementation(m1);
        origIsEqualToNumber[n] = method_getImplementation(m2);
        origCompare[n] = method_getImplementation(m3);
        class_replaceMethod(c, @selector(isEqual:), (IMP)wIsEqual, method_getTypeEncoding(m1));
        class_replaceMethod(c, @selector(isEqualToNumber:), (IMP)wIsEqualToNumber, method_getTypeEncoding(m2));
        class_replaceMethod(c, @selector(compare:), (IMP)wCompare, method_getTypeEncoding(m3));
        n++;
    }
}

__attribute__((visibility("default")))
@interface NSConstantIntegerNumber : NSNumber
@end
@implementation NSConstantIntegerNumber
IMMORTAL
- (const char *)objCType { return FIELD(const char *, self, 1); }
- (long long)longLongValue { return FIELD(int64_t, self, 2); }
- (unsigned long long)unsignedLongLongValue { return (unsigned long long)FIELD(int64_t, self, 2); }
- (long)longValue { return (long)FIELD(int64_t, self, 2); }
- (unsigned long)unsignedLongValue { return (unsigned long)FIELD(int64_t, self, 2); }
- (NSInteger)integerValue { return (NSInteger)FIELD(int64_t, self, 2); }
- (NSUInteger)unsignedIntegerValue { return (NSUInteger)FIELD(int64_t, self, 2); }
- (int)intValue { return (int)FIELD(int64_t, self, 2); }
- (unsigned int)unsignedIntValue { return (unsigned int)FIELD(int64_t, self, 2); }
- (short)shortValue { return (short)FIELD(int64_t, self, 2); }
- (char)charValue { return (char)FIELD(int64_t, self, 2); }
- (unsigned char)unsignedCharValue { return (unsigned char)FIELD(int64_t, self, 2); }
- (BOOL)boolValue { return FIELD(int64_t, self, 2) != 0; }
- (double)doubleValue { return (double)FIELD(int64_t, self, 2); }
- (float)floatValue { return (float)FIELD(int64_t, self, 2); }
- (void)getValue:(void *)v {
    const char *t = [self objCType];
    int64_t x = FIELD(int64_t, self, 2);
    switch (t ? t[0] : 'q') {
        case 'c': case 'C': case 'B': *(int8_t *)v = (int8_t)x; break;
        case 's': case 'S': *(int16_t *)v = (int16_t)x; break;
        case 'i': case 'I': *(int32_t *)v = (int32_t)x; break;
        default: *(int64_t *)v = x; break;
    }
}
- (NSString *)stringValue { return [CLS(NSString) stringWithFormat:@"%lld", (long long)FIELD(int64_t, self, 2)]; }
- (id)_macboxRealNumber {
    const char *t = [self objCType];
    if (t && (t[0] == 'Q' || t[0] == 'L' || t[0] == 'I' || t[0] == 'S' || t[0] == 'C'))
        return [CLS(NSNumber) numberWithUnsignedLongLong:(unsigned long long)FIELD(int64_t, self, 2)];
    return [CLS(NSNumber) numberWithLongLong:FIELD(int64_t, self, 2)];
}
REALNUMBER_FORWARDS
- (NSString *)description { return [self stringValue]; }
@end

__attribute__((visibility("default")))
@interface NSConstantDoubleNumber : NSNumber
@end
@implementation NSConstantDoubleNumber
IMMORTAL
- (const char *)objCType { return "d"; }
- (double)doubleValue { return FIELD(double, self, 1); }
- (float)floatValue { return (float)FIELD(double, self, 1); }
- (long long)longLongValue { return (long long)FIELD(double, self, 1); }
- (NSInteger)integerValue { return (NSInteger)FIELD(double, self, 1); }
- (int)intValue { return (int)FIELD(double, self, 1); }
- (BOOL)boolValue { return FIELD(double, self, 1) != 0; }
- (void)getValue:(void *)v { *(double *)v = FIELD(double, self, 1); }
- (NSString *)stringValue { return [CLS(NSString) stringWithFormat:@"%.17g", FIELD(double, self, 1)]; }
- (id)_macboxRealNumber { return [CLS(NSNumber) numberWithDouble:FIELD(double, self, 1)]; }
REALNUMBER_FORWARDS
- (NSString *)description { return [self stringValue]; }
@end

__attribute__((visibility("default")))
@interface NSConstantFloatNumber : NSNumber
@end
@implementation NSConstantFloatNumber
IMMORTAL
- (const char *)objCType { return "f"; }
- (float)floatValue { return *(float *)((char *)self + 8); }
- (double)doubleValue { return (double)*(float *)((char *)self + 8); }
- (long long)longLongValue { return (long long)*(float *)((char *)self + 8); }
- (NSInteger)integerValue { return (NSInteger)*(float *)((char *)self + 8); }
- (int)intValue { return (int)*(float *)((char *)self + 8); }
- (BOOL)boolValue { return *(float *)((char *)self + 8) != 0; }
- (void)getValue:(void *)v { *(float *)v = *(float *)((char *)self + 8); }
- (NSString *)stringValue { return [CLS(NSString) stringWithFormat:@"%.9g", (double)*(float *)((char *)self + 8)]; }
- (id)_macboxRealNumber { return [CLS(NSNumber) numberWithFloat:*(float *)((char *)self + 8)]; }
REALNUMBER_FORWARDS
- (NSString *)description { return [self stringValue]; }
@end
#endif
