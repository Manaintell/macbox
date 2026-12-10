/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * clang >= 17 predefines TARGET_OS_* for Darwin targets (-fdefine-target-os-macros);
 * this header only fills gaps for older compilers. */
#ifndef _MACBOX_TARGETCONDITIONALS_H
#define _MACBOX_TARGETCONDITIONALS_H
#ifndef TARGET_OS_MAC
#define TARGET_OS_MAC 1
#define TARGET_OS_OSX 1
#define TARGET_OS_IPHONE 0
#define TARGET_OS_IOS 0
#define TARGET_OS_SIMULATOR 0
#endif
#ifndef TARGET_CPU_X86_64
#if defined(__x86_64__)
#define TARGET_CPU_X86_64 1
#define TARGET_CPU_ARM64 0
#else
#define TARGET_CPU_X86_64 0
#define TARGET_CPU_ARM64 1
#endif
#endif
#define TARGET_RT_64_BIT 1
#endif
