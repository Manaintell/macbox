/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0 */
#ifndef _MACBOX_SYS_TIME_H
#define _MACBOX_SYS_TIME_H
#include <time.h>
struct timeval { __darwin_time_t tv_sec; __darwin_suseconds_t tv_usec; };
struct timezone { int tz_minuteswest; int tz_dsttime; };
__BEGIN_DECLS
int gettimeofday(struct timeval *tv, void *tz);
__END_DECLS
#endif
