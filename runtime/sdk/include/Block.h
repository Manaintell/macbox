/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * Blocks runtime entry points (Darling's libsystem_blocks, re-exported by libSystem). */
#ifndef _MACBOX_BLOCK_H
#define _MACBOX_BLOCK_H
#include <_macbox_cdefs.h>
__BEGIN_DECLS
void *_Block_copy(const void *aBlock);
void _Block_release(const void *aBlock);
__END_DECLS
#define Block_copy(...) ((__typeof(__VA_ARGS__))_Block_copy((const void *)(__VA_ARGS__)))
#define Block_release(...) _Block_release((const void *)(__VA_ARGS__))
#endif
