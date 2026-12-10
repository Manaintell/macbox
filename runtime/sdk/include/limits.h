/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * Reuses clang's builtin <limits.h> (LLVM, Apache-2.0 WITH LLVM-exception)
 * and adds the Darwin path limits (PATH_MAX=1024, NAME_MAX=255). */
#ifndef _MACBOX_LIMITS_H
#define _MACBOX_LIMITS_H
#include_next <limits.h>
#define PATH_MAX 1024
#define NAME_MAX 255
#define OPEN_MAX 10240
#define ARG_MAX (1024 * 1024)
#define PIPE_BUF 512
#endif
