/* C entry points for macbox's clean-room Dispatch overlay. The SDK's API notes hide the libdispatch
 * C functions from Swift ("use DispatchQueue.async instead"), so the overlay calls these wrappers. */
#include <dispatch/dispatch.h>
#include <stdint.h>
static inline dispatch_time_t realapps_dispatch_time(dispatch_time_t when, int64_t delta) { return dispatch_time(when, delta); }
static inline void realapps_dispatch_after(dispatch_time_t when, dispatch_queue_t q, dispatch_block_t b) { dispatch_after(when, q, b); }
static inline void realapps_dispatch_async(dispatch_queue_t q, dispatch_block_t b) { dispatch_async(q, b); }
static inline void realapps_dispatch_sync(dispatch_queue_t q, dispatch_block_t b) { dispatch_sync(q, b); }
static inline dispatch_queue_t realapps_global_queue(long identifier) { return dispatch_get_global_queue(identifier, 0); }
static inline dispatch_queue_t realapps_main_queue(void) { return dispatch_get_main_queue(); }
static inline dispatch_queue_t realapps_queue_create(const char *label, int concurrent) {
  return dispatch_queue_create(label, concurrent ? DISPATCH_QUEUE_CONCURRENT : DISPATCH_QUEUE_SERIAL);
}
static inline dispatch_group_t realapps_group_create(void) { return dispatch_group_create(); }
static inline void realapps_group_async(dispatch_group_t g, dispatch_queue_t q, dispatch_block_t b) { dispatch_group_async(g, q, b); }
static inline long realapps_group_wait(dispatch_group_t g, dispatch_time_t t) { return dispatch_group_wait(g, t); }
static inline void realapps_group_notify(dispatch_group_t g, dispatch_queue_t q, dispatch_block_t b) { dispatch_group_notify(g, q, b); }
static inline void realapps_group_enter(dispatch_group_t g) { dispatch_group_enter(g); }
static inline void realapps_group_leave(dispatch_group_t g) { dispatch_group_leave(g); }
static inline dispatch_semaphore_t realapps_sema_create(long v) { return dispatch_semaphore_create(v); }
static inline long realapps_sema_wait(dispatch_semaphore_t s, dispatch_time_t t) { return dispatch_semaphore_wait(s, t); }
static inline long realapps_sema_signal(dispatch_semaphore_t s) { return dispatch_semaphore_signal(s); }
