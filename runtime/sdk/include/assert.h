/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * Uses libsystem_c's __assert_rtn(func, file, line, expr). */
#include <_macbox_cdefs.h>
#undef assert
#ifdef NDEBUG
#define assert(e) ((void)0)
#else
__BEGIN_DECLS
void __assert_rtn(const char *func, const char *file, int line, const char *expr) __dead2;
__END_DECLS
#define assert(e) (__builtin_expect(!(e), 0) ? __assert_rtn(__func__, __FILE__, __LINE__, #e) : (void)0)
#endif
#ifndef __cplusplus
#define static_assert _Static_assert
#endif
