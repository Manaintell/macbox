/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * Core Objective-C types for Darling's libobjc.A.dylib (Apple objc4-derived,
 * modern runtime). On x86_64 macOS BOOL is `signed char` (OBJC_BOOL_IS_BOOL=0);
 * on arm64 it is `bool`. */
#ifndef _MACBOX_OBJC_OBJC_H
#define _MACBOX_OBJC_OBJC_H
#include <_macbox_cdefs.h>
#include <stdbool.h>

typedef struct objc_class *Class;
struct objc_object { Class isa; };
typedef struct objc_object *id;
typedef struct objc_selector *SEL;
typedef void (*IMP)(void);

#if defined(__arm64__) || defined(__aarch64__)
#define OBJC_BOOL_IS_BOOL 1
typedef bool BOOL;
#else
#define OBJC_BOOL_IS_BOOL 0
typedef signed char BOOL;
#endif
#if __has_feature(objc_bool)
#define YES __objc_yes
#define NO  __objc_no
#else
#define YES ((BOOL)1)
#define NO  ((BOOL)0)
#endif
/* As on Darwin, nil/Nil are null *pointers* (not (id)0), so `error:nil` can be
 * passed to an NSError ** parameter without a warning. */
#ifndef nil
#ifdef __cplusplus
#define nil __null
#else
#define nil ((void *)0)
#endif
#endif
#ifndef Nil
#ifdef __cplusplus
#define Nil __null
#else
#define Nil ((void *)0)
#endif
#endif

#define OBJC_EXPORT extern __attribute__((visibility("default")))
#define OBJC_ROOT_CLASS __attribute__((objc_root_class))
#define NS_RETURNS_RETAINED __attribute__((ns_returns_retained))
#define NS_RETURNS_NOT_RETAINED __attribute__((ns_returns_not_retained))
#define NS_REQUIRES_NIL_TERMINATION __attribute__((sentinel(0, 1)))
#define NS_DESIGNATED_INITIALIZER __attribute__((objc_designated_initializer))
#define NS_UNAVAILABLE __attribute__((unavailable))
#define NS_AUTOMATED_REFCOUNT_UNAVAILABLE __attribute__((unavailable("not available in automatic reference counting mode")))
#if __has_feature(objc_arc)
#define __MACBOX_ARC_UNAVAILABLE NS_AUTOMATED_REFCOUNT_UNAVAILABLE
#else
#define __MACBOX_ARC_UNAVAILABLE
#endif

__BEGIN_DECLS
OBJC_EXPORT const char *sel_getName(SEL sel);
OBJC_EXPORT SEL sel_registerName(const char *str);
OBJC_EXPORT SEL sel_getUid(const char *str);
OBJC_EXPORT BOOL sel_isEqual(SEL a, SEL b);
OBJC_EXPORT const char *object_getClassName(id obj);
OBJC_EXPORT Class object_getClass(id obj);
__END_DECLS
#endif
