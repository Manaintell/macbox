/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * The NSObject root class and protocol. The class itself lives in Darling's
 * libobjc.A.dylib (_OBJC_CLASS_$_NSObject, verified with llvm-nm); the
 * Foundation-level extras (description etc.) are categories in Foundation. */
#ifndef _MACBOX_OBJC_NSOBJECT_H
#define _MACBOX_OBJC_NSOBJECT_H
#include <objc/objc.h>
#include <objc/NSObjCRuntime.h>
#ifdef __OBJC__

@class NSString, NSMethodSignature, NSInvocation, Protocol;
struct _NSZone;
typedef struct _NSZone NSZone;

@protocol NSObject
- (BOOL)isEqual:(id)object;
@property (readonly) NSUInteger hash;
@property (readonly) Class superclass;
- (Class)class;
- (instancetype)self;
- (id)performSelector:(SEL)aSelector;
- (id)performSelector:(SEL)aSelector withObject:(id)object;
- (id)performSelector:(SEL)aSelector withObject:(id)object1 withObject:(id)object2;
- (BOOL)isProxy;
- (BOOL)isKindOfClass:(Class)aClass;
- (BOOL)isMemberOfClass:(Class)aClass;
- (BOOL)conformsToProtocol:(Protocol *)aProtocol;
- (BOOL)respondsToSelector:(SEL)aSelector;
- (instancetype)retain __MACBOX_ARC_UNAVAILABLE;
- (oneway void)release __MACBOX_ARC_UNAVAILABLE;
- (instancetype)autorelease __MACBOX_ARC_UNAVAILABLE;
- (NSUInteger)retainCount __MACBOX_ARC_UNAVAILABLE;
- (NSZone *)zone __MACBOX_ARC_UNAVAILABLE;
@property (readonly, copy) NSString *description;
@optional
@property (readonly, copy) NSString *debugDescription;
@end

OBJC_ROOT_CLASS
@interface NSObject <NSObject> {
    Class isa;
}
+ (void)load;
+ (void)initialize;
- (instancetype)init;
+ (instancetype)new;
+ (instancetype)allocWithZone:(NSZone *)zone;
+ (instancetype)alloc;
- (void)dealloc;
- (void)finalize;
- (id)copy;
- (id)mutableCopy;
+ (Class)superclass;
+ (Class)class;
+ (BOOL)instancesRespondToSelector:(SEL)aSelector;
+ (BOOL)conformsToProtocol:(Protocol *)protocol;
- (IMP)methodForSelector:(SEL)aSelector;
+ (IMP)instanceMethodForSelector:(SEL)aSelector;
- (void)doesNotRecognizeSelector:(SEL)aSelector;
- (id)forwardingTargetForSelector:(SEL)aSelector;
+ (BOOL)isSubclassOfClass:(Class)aClass;
+ (NSUInteger)hash;
+ (NSString *)description;
@end

#endif /* __OBJC__ */
#endif
