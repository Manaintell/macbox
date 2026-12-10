/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * Darwin errno values. Values are Darwin-specific (e.g. EAGAIN=35, not 11)
 * and were cross-checked against darling-xnu bsd/sys/errno.h (APSL-2.0):
 * https://github.com/darlinghq/darling-xnu/blob/master/bsd/sys/errno.h */
#ifndef _MACBOX_ERRNO_H
#define _MACBOX_ERRNO_H
#include <_macbox_cdefs.h>
__BEGIN_DECLS
extern int *__error(void);   /* libsystem_kernel: ___error */
__END_DECLS
#define errno (*__error())

#define EPERM 1
#define ENOENT 2
#define ESRCH 3
#define EINTR 4
#define EIO 5
#define ENXIO 6
#define E2BIG 7
#define ENOEXEC 8
#define EBADF 9
#define ECHILD 10
#define EDEADLK 11
#define ENOMEM 12
#define EACCES 13
#define EFAULT 14
#define EBUSY 16
#define EEXIST 17
#define EXDEV 18
#define ENODEV 19
#define ENOTDIR 20
#define EISDIR 21
#define EINVAL 22
#define ENFILE 23
#define EMFILE 24
#define ENOTTY 25
#define EFBIG 27
#define ENOSPC 28
#define ESPIPE 29
#define EROFS 30
#define EMLINK 31
#define EPIPE 32
#define EDOM 33
#define ERANGE 34
#define EAGAIN 35
#define EWOULDBLOCK EAGAIN
#define EINPROGRESS 36
#define EALREADY 37
#define ENOTSOCK 38
#define ENOTSUP 45
#define EADDRINUSE 48
#define ECONNRESET 54
#define ETIMEDOUT 60
#define ECONNREFUSED 61
#define ELOOP 62
#define ENAMETOOLONG 63
#define ENOTEMPTY 66
#define ENOSYS 78
#define EOVERFLOW 84
#define ECANCELED 89
#define EILSEQ 92
#define EOPNOTSUPP 102
#endif
