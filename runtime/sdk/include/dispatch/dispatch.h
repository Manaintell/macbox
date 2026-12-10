/* macbox clean-room SDK -- Grand Central Dispatch subset.
 * SPDX-License-Identifier: MIT OR Apache-2.0
 * Written from scratch for macbox. Backed by Darling's libdispatch
 * (/usr/lib/system/libdispatch.dylib, re-exported by libSystem).
 * Constants cross-checked against darling-libdispatch (Apache-2.0):
 *   dispatch/time.h  (DISPATCH_TIME_NOW 0, DISPATCH_TIME_FOREVER ~0, NSEC_PER_*)
 *   dispatch/queue.h (DISPATCH_QUEUE_PRIORITY_*, DISPATCH_QUEUE_SERIAL NULL,
 *                     DISPATCH_QUEUE_CONCURRENT = &_dispatch_queue_attr_concurrent,
 *                     main queue = &_dispatch_main_q)
 *   sys/qos.h        (QOS_CLASS_* values)
 * In Objective-C the dispatch types are Objective-C objects (as with
 * OS_OBJECT_USE_OBJC=1 on macOS), so ARC manages them and they can be stored in
 * strong properties; Darling's libdispatch provides the OS_dispatch_* classes. */
#ifndef _MACBOX_DISPATCH_H
#define _MACBOX_DISPATCH_H
#include <_macbox_cdefs.h>
#include <stdbool.h>
#ifdef __OBJC__
#include <objc/NSObject.h>
#endif

#define DISPATCH_API_VERSION 20181008

#ifdef __OBJC__
#define OS_OBJECT_USE_OBJC 1
@protocol OS_object <NSObject>
@end
#define __MACBOX_DISPATCH_DECL(name, super) \
    @protocol OS_##name <OS_##super> \
    @end \
    typedef NSObject<OS_##name> *name##_t
@protocol OS_dispatch_object <OS_object>
@end
typedef NSObject<OS_dispatch_object> *dispatch_object_t;
__MACBOX_DISPATCH_DECL(dispatch_queue, dispatch_object);
__MACBOX_DISPATCH_DECL(dispatch_queue_global, dispatch_queue);
__MACBOX_DISPATCH_DECL(dispatch_queue_serial, dispatch_queue);
__MACBOX_DISPATCH_DECL(dispatch_queue_main, dispatch_queue_serial);
__MACBOX_DISPATCH_DECL(dispatch_queue_concurrent, dispatch_queue);
__MACBOX_DISPATCH_DECL(dispatch_queue_attr, dispatch_object);
__MACBOX_DISPATCH_DECL(dispatch_group, dispatch_object);
__MACBOX_DISPATCH_DECL(dispatch_semaphore, dispatch_object);
__MACBOX_DISPATCH_DECL(dispatch_source, dispatch_object);
#define __MACBOX_DISPATCH_BRIDGE(type, expr) ((__bridge type)(expr))
#define __MACBOX_DISPATCH_RETURNS_RETAINED __attribute__((ns_returns_retained))
#if __has_feature(objc_arc)
#define __MACBOX_DISPATCH_ARC_UNAVAILABLE __attribute__((unavailable("not available in automatic reference counting mode")))
#else
#define __MACBOX_DISPATCH_ARC_UNAVAILABLE
#endif
#else
#define OS_OBJECT_USE_OBJC 0
typedef void *dispatch_object_t;
typedef struct dispatch_queue_s *dispatch_queue_t;
typedef struct dispatch_queue_s *dispatch_queue_global_t;
typedef struct dispatch_queue_s *dispatch_queue_serial_t;
typedef struct dispatch_queue_s *dispatch_queue_main_t;
typedef struct dispatch_queue_s *dispatch_queue_concurrent_t;
typedef struct dispatch_queue_attr_s *dispatch_queue_attr_t;
typedef struct dispatch_group_s *dispatch_group_t;
typedef struct dispatch_semaphore_s *dispatch_semaphore_t;
typedef struct dispatch_source_s *dispatch_source_t;
#define __MACBOX_DISPATCH_BRIDGE(type, expr) ((type)(expr))
#define __MACBOX_DISPATCH_RETURNS_RETAINED
#define __MACBOX_DISPATCH_ARC_UNAVAILABLE
#endif

typedef void (*dispatch_function_t)(void *);
#ifdef __BLOCKS__
typedef void (^dispatch_block_t)(void);
#endif
struct timespec;
typedef uint64_t dispatch_time_t;
typedef long dispatch_once_t;
typedef long dispatch_queue_priority_t;
typedef const struct dispatch_source_type_s *dispatch_source_type_t;

#define NSEC_PER_SEC 1000000000ull
#define NSEC_PER_MSEC 1000000ull
#define USEC_PER_SEC 1000000ull
#define NSEC_PER_USEC 1000ull
#define DISPATCH_TIME_NOW (0ull)
#define DISPATCH_TIME_FOREVER (~0ull)
#define DISPATCH_WALLTIME_NOW (~1ull)

#define DISPATCH_QUEUE_PRIORITY_HIGH 2
#define DISPATCH_QUEUE_PRIORITY_DEFAULT 0
#define DISPATCH_QUEUE_PRIORITY_LOW (-2)
#define DISPATCH_QUEUE_PRIORITY_BACKGROUND INT16_MIN

typedef enum {
    QOS_CLASS_USER_INTERACTIVE = 0x21, QOS_CLASS_USER_INITIATED = 0x19, QOS_CLASS_DEFAULT = 0x15,
    QOS_CLASS_UTILITY = 0x11, QOS_CLASS_BACKGROUND = 0x09, QOS_CLASS_UNSPECIFIED = 0x00
} qos_class_t;

__BEGIN_DECLS
extern struct dispatch_queue_s _dispatch_main_q;
extern struct dispatch_queue_attr_s _dispatch_queue_attr_concurrent;
extern const struct dispatch_source_type_s _dispatch_source_type_timer;
__END_DECLS
#define dispatch_get_main_queue() __MACBOX_DISPATCH_BRIDGE(dispatch_queue_main_t, &(_dispatch_main_q))
#define DISPATCH_QUEUE_SERIAL ((dispatch_queue_attr_t)0)
#define DISPATCH_QUEUE_CONCURRENT __MACBOX_DISPATCH_BRIDGE(dispatch_queue_attr_t, &(_dispatch_queue_attr_concurrent))
#define DISPATCH_TARGET_QUEUE_DEFAULT ((dispatch_queue_t)0)
#define DISPATCH_SOURCE_TYPE_TIMER (&_dispatch_source_type_timer)
#define DISPATCH_APPLY_AUTO ((dispatch_queue_t)0)

__BEGIN_DECLS
dispatch_time_t dispatch_time(dispatch_time_t when, int64_t delta);
dispatch_time_t dispatch_walltime(const struct timespec *when, int64_t delta);

dispatch_queue_global_t dispatch_get_global_queue(long identifier, unsigned long flags);
dispatch_queue_t dispatch_queue_create(const char *label, dispatch_queue_attr_t attr) __MACBOX_DISPATCH_RETURNS_RETAINED;
dispatch_queue_attr_t dispatch_queue_attr_make_with_qos_class(dispatch_queue_attr_t attr, qos_class_t qos_class, int relative_priority);
const char *dispatch_queue_get_label(dispatch_queue_t queue);
void dispatch_set_target_queue(dispatch_object_t object, dispatch_queue_t queue);
void dispatch_main(void) __dead2;
void *dispatch_get_specific(const void *key);
void dispatch_queue_set_specific(dispatch_queue_t queue, const void *key, void *context, dispatch_function_t destructor);

void dispatch_async_f(dispatch_queue_t queue, void *context, dispatch_function_t work);
void dispatch_sync_f(dispatch_queue_t queue, void *context, dispatch_function_t work);
void dispatch_after_f(dispatch_time_t when, dispatch_queue_t queue, void *context, dispatch_function_t work);
void dispatch_once_f(dispatch_once_t *predicate, void *context, dispatch_function_t function);

void dispatch_retain(dispatch_object_t object) __MACBOX_DISPATCH_ARC_UNAVAILABLE;
void dispatch_release(dispatch_object_t object) __MACBOX_DISPATCH_ARC_UNAVAILABLE;
void dispatch_suspend(dispatch_object_t object);
void dispatch_resume(dispatch_object_t object);
void dispatch_activate(dispatch_object_t object);

dispatch_group_t dispatch_group_create(void) __MACBOX_DISPATCH_RETURNS_RETAINED;
void dispatch_group_enter(dispatch_group_t group);
void dispatch_group_leave(dispatch_group_t group);
long dispatch_group_wait(dispatch_group_t group, dispatch_time_t timeout);

dispatch_semaphore_t dispatch_semaphore_create(long value) __MACBOX_DISPATCH_RETURNS_RETAINED;
long dispatch_semaphore_wait(dispatch_semaphore_t dsema, dispatch_time_t timeout);
long dispatch_semaphore_signal(dispatch_semaphore_t dsema);

dispatch_source_t dispatch_source_create(dispatch_source_type_t type, uintptr_t handle, unsigned long mask, dispatch_queue_t queue) __MACBOX_DISPATCH_RETURNS_RETAINED;
void dispatch_source_set_timer(dispatch_source_t source, dispatch_time_t start, uint64_t interval, uint64_t leeway);
void dispatch_source_cancel(dispatch_source_t source);
unsigned long dispatch_source_get_data(dispatch_source_t source);

#ifdef __BLOCKS__
void dispatch_async(dispatch_queue_t queue, dispatch_block_t block);
void dispatch_sync(dispatch_queue_t queue, __attribute__((noescape)) dispatch_block_t block);
void dispatch_after(dispatch_time_t when, dispatch_queue_t queue, dispatch_block_t block);
void dispatch_barrier_async(dispatch_queue_t queue, dispatch_block_t block);
void dispatch_barrier_sync(dispatch_queue_t queue, __attribute__((noescape)) dispatch_block_t block);
void dispatch_apply(size_t iterations, dispatch_queue_t queue, __attribute__((noescape)) void (^block)(size_t));
void dispatch_once(dispatch_once_t *predicate, __attribute__((noescape)) dispatch_block_t block);
void dispatch_group_async(dispatch_group_t group, dispatch_queue_t queue, dispatch_block_t block);
void dispatch_group_notify(dispatch_group_t group, dispatch_queue_t queue, dispatch_block_t block);
void dispatch_source_set_event_handler(dispatch_source_t source, dispatch_block_t handler);
void dispatch_source_set_cancel_handler(dispatch_source_t source, dispatch_block_t handler);
#endif
__END_DECLS
#endif
