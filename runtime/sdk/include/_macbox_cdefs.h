/*
 * macbox clean-room SDK -- internal base definitions.
 * SPDX-License-Identifier: MIT OR Apache-2.0
 *
 * Written from scratch for macbox. No Apple header text was copied.
 * Type widths and ABI facts below were cross-checked against Darling's
 * open-source (APSL-2.0) sources, used only as a factual reference:
 *   https://github.com/darlinghq/darling-xnu  bsd/sys/stat.h, bsd/sys/_types/*
 *   https://github.com/darlinghq/darling-libpthread include/sys/_pthread/_pthread_types.h
 * Target ABI: Darwin x86_64 (LP64), 64-bit inodes, as run by Darling.
 */
#ifndef _MACBOX_CDEFS_H
#define _MACBOX_CDEFS_H

#ifdef __cplusplus
#define __BEGIN_DECLS extern "C" {
#define __END_DECLS }
#else
#define __BEGIN_DECLS
#define __END_DECLS
#endif

#ifndef __restrict
#define __restrict restrict
#endif
#define __dead2 __attribute__((__noreturn__))
#define __printflike(f, a) __attribute__((__format__(__printf__, f, a)))

/* On x86_64 macOS the 64-bit-inode variants of stat()/readdir() etc. are the
 * default ABI; the symbols carry a "$INODE64" suffix (verified with llvm-nm on
 * Darling's /usr/lib/system/libsystem_kernel.dylib and libsystem_c.dylib). */
#if defined(__x86_64__)
#define __MACBOX_INODE64(sym) __asm("_" #sym "$INODE64")
#else
#define __MACBOX_INODE64(sym)
#endif
/* Apple's SDK binds fopen/fdopen/popen/realpath to their "$DARWIN_EXTSN"
 * (POSIX-conforming) variants; Darling exports both (verified with llvm-nm). */
#if defined(__x86_64__)
#define __MACBOX_EXTSN(sym) __asm("_" #sym "$DARWIN_EXTSN")
#else
#define __MACBOX_EXTSN(sym)
#endif

#include <stddef.h>   /* clang builtin: size_t, ptrdiff_t, NULL, offsetof */
#include <stdint.h>   /* clang builtin: intN_t, uintN_t */
#include <stdarg.h>   /* clang builtin: va_list */

typedef long               __darwin_ssize_t;
typedef int32_t            __darwin_dev_t;
typedef uint16_t           __darwin_mode_t;
typedef uint64_t           __darwin_ino64_t;
typedef uint32_t           __darwin_uid_t;
typedef uint32_t           __darwin_gid_t;
typedef int32_t            __darwin_pid_t;
typedef int64_t            __darwin_off_t;
typedef long               __darwin_time_t;
typedef int32_t            __darwin_suseconds_t;
typedef uint32_t           __darwin_useconds_t;
typedef int64_t            __darwin_blkcnt_t;
typedef int32_t            __darwin_blksize_t;

#endif
