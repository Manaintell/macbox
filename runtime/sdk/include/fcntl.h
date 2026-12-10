/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * Darwin open(2)/fcntl(2) flags. Note O_CREAT=0x200 (Linux uses 0100).
 * Cross-checked against darling-xnu bsd/sys/fcntl.h (APSL-2.0):
 * https://github.com/darlinghq/darling-xnu/blob/master/bsd/sys/fcntl.h */
#ifndef _MACBOX_FCNTL_H
#define _MACBOX_FCNTL_H
#include <sys/types.h>

#define O_RDONLY    0x0000
#define O_WRONLY    0x0001
#define O_RDWR      0x0002
#define O_ACCMODE   0x0003
#define O_NONBLOCK  0x00000004
#define O_APPEND    0x00000008
#define O_NOFOLLOW  0x00000100
#define O_CREAT     0x00000200
#define O_TRUNC     0x00000400
#define O_EXCL      0x00000800
#define O_NOCTTY    0x00020000
#define O_DIRECTORY 0x00100000
#define O_CLOEXEC   0x01000000

#define F_DUPFD 0
#define F_GETFD 1
#define F_SETFD 2
#define F_GETFL 3
#define F_SETFL 4
#define FD_CLOEXEC 1
#define AT_FDCWD (-2)

__BEGIN_DECLS
int open(const char *path, int oflag, ...);
int openat(int fd, const char *path, int oflag, ...);
int creat(const char *path, mode_t mode);
int fcntl(int fd, int cmd, ...);
__END_DECLS
#endif
