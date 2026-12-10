/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * Darwin x86_64 primitive system types (widths per darling-xnu bsd/sys/_types). */
#ifndef _MACBOX_SYS_TYPES_H
#define _MACBOX_SYS_TYPES_H
#include <_macbox_cdefs.h>

typedef __darwin_ssize_t     ssize_t;
typedef __darwin_dev_t       dev_t;
typedef __darwin_mode_t      mode_t;     /* 16-bit on Darwin */
typedef uint16_t             nlink_t;
typedef __darwin_ino64_t     ino_t;      /* 64-bit inodes */
typedef __darwin_ino64_t     ino64_t;
typedef __darwin_uid_t       uid_t;
typedef __darwin_gid_t       gid_t;
typedef __darwin_pid_t       pid_t;
typedef __darwin_off_t       off_t;
typedef __darwin_time_t      time_t;
typedef __darwin_suseconds_t suseconds_t;
typedef __darwin_useconds_t  useconds_t;
typedef __darwin_blkcnt_t    blkcnt_t;
typedef __darwin_blksize_t   blksize_t;
typedef unsigned long        clock_t;
typedef int32_t              id_t;
typedef unsigned char        u_char;
typedef unsigned short       u_short;
typedef unsigned int         u_int;
typedef unsigned long        u_long;
typedef uint8_t              u_int8_t;
typedef uint16_t             u_int16_t;
typedef uint32_t             u_int32_t;
typedef uint64_t             u_int64_t;
#endif
