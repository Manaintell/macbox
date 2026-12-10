/* macbox compat2 - private shared declarations.
 * SPDX-License-Identifier: MIT OR Apache-2.0
 * Written from scratch for macbox. Declares the few libSystem/dyld functions that the
 * clean-room SDK (runtime/sdk/include) does not declare yet, and the helpers every
 * compat2 module uses to install methods. */
#ifndef MBX_COMMON_H
#define MBX_COMMON_H
#import <Foundation/Foundation.h>
#import <objc/runtime.h>
#import <objc/message.h>

/* libSystem / dyld (Darwin ABI facts; values match <dlfcn.h>, <sys/mman.h>, <mach-o/dyld.h>). */
extern void *dlopen(const char *path, int mode);
extern void *dlsym(void *handle, const char *symbol);
extern char *dlerror(void);
#define MBX_RTLD_LAZY 0x1
#define MBX_RTLD_NOW 0x2
#define MBX_RTLD_LOCAL 0x4
#define MBX_RTLD_DEFAULT ((void *)-2)
struct mach_header;
extern void _dyld_register_func_for_add_image(void (*func)(const struct mach_header *mh, intptr_t slide));
extern int mprotect(void *addr, size_t len, int prot);
extern int getpagesize(void);
#define MBX_PROT_READ 0x1
#define MBX_PROT_WRITE 0x2
extern Class object_getClass(id obj);

/* Foundation API the clean-room SDK does not declare yet (Darling implements all of it). */
@interface NSIndexSet (MBXDecls)
- (void)enumerateRangesUsingBlock:(void (^)(NSRange range, BOOL *stop))block;
@end
@interface NSObject (MBXStreamDecls) /* NSStream, NSInputStream, NSOutputStream */
- (void)open;
- (void)close;
- (NSInteger)read:(uint8_t *)buffer maxLength:(NSUInteger)len;
- (NSInteger)write:(const uint8_t *)buffer maxLength:(NSUInteger)len;
- (NSError *)streamError;
@end
@interface NSObject (MBXCoderDecls) /* NSCoder keyed coding */
- (void)encodeObject:(id)object forKey:(NSString *)key;
- (id)decodeObjectForKey:(NSString *)key;
- (void)encodeInteger:(NSInteger)value forKey:(NSString *)key;
- (NSInteger)decodeIntegerForKey:(NSString *)key;
- (BOOL)allowsKeyedCoding;
- (int64_t)decodeInt64ForKey:(NSString *)key;
@end

/* Logging: MACBOX_COMPAT2_VERBOSE=1 prints every installed method and probe decision. */
extern int mbx_verbose;
#define MBX_LOG(...) do { if (mbx_verbose) { fprintf(stderr, "macbox compat2: " __VA_ARGS__); fputc('\n', stderr); } } while (0)

/* Disable switches: MACBOX_COMPAT2_DISABLE=urlsession,components,table,document,foundation,... */
BOOL mbx_disabled(const char *feature);

/* Installs imp for sel on cls (instance side) or its metaclass (meta=YES), replacing any
 * existing method (Darling's own, Fix 3's, or an inherited one). Returns the previous IMP
 * that the class (or its superclasses) answered with, or NULL. */
IMP mbx_replace(Class cls, BOOL meta, SEL sel, IMP imp, const char *types);
/* Adds only when the class (including superclasses) does not respond to sel. */
BOOL mbx_add(Class cls, BOOL meta, SEL sel, IMP imp, const char *types);

/* Module installers. Foundation modules run from the constructor; AppKit modules run once
 * AppKit's classes are registered (dyld image-add callback). */
void mbx_install_urlsession(void);
void mbx_install_components(void);
void mbx_install_foundation_fixes(void);
void mbx_install_tableview(void);
void mbx_install_document(void);

#endif
