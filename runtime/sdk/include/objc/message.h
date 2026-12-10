/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * objc_msgSend family with OBJC_OLD_DISPATCH_PROTOTYPES=0 semantics: callers
 * must cast to the exact function type, e.g.
 *   ((id (*)(id, SEL))objc_msgSend)(obj, sel_registerName("description")) */
#ifndef _MACBOX_OBJC_MESSAGE_H
#define _MACBOX_OBJC_MESSAGE_H
#include <objc/objc.h>
struct objc_super { __unsafe_unretained id receiver; __unsafe_unretained Class super_class; };
__BEGIN_DECLS
OBJC_EXPORT void objc_msgSend(void);
OBJC_EXPORT void objc_msgSendSuper(void);
OBJC_EXPORT void objc_msgSend_stret(void);
OBJC_EXPORT void objc_msgSend_fpret(void);
__END_DECLS
#endif
