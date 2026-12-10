/* macbox inspector: declarations the clean-room SDK (runtime/sdk) does not carry.
 * Written from scratch for macbox. SPDX-License-Identifier: MIT OR Apache-2.0
 *
 * Socket constants and struct layouts are Darwin facts, cross-checked against Darling's
 * open-source xnu (darling-xnu/bsd/sys/socket.h, bsd/sys/un.h): AF_UNIX = 1,
 * SOCK_STREAM = 1, sockaddr_un = { u_char sun_len; sa_family_t sun_family; char sun_path[104]; }.
 * Only facts were used; no header text was copied.
 *
 * The AppKit methods below exist in Darling's AppKit (checked with llvm-nm against
 * /usr/libexec/darling/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit,
 * Darling v0.1.20260608): -[NSView convertRect:toView:], -[NSView identifier],
 * -[NSView isHiddenOrHasHiddenAncestor], -[NSApplication windows]. They are declared as
 * categories (interface only, no symbols) so the dylib can message them; the dylib never
 * references an AppKit class symbol, so it does not link AppKit at all. */
#ifndef MACBOX_INSPECTOR_DECLS_H
#define MACBOX_INSPECTOR_DECLS_H

#import <AppKit/AppKit.h>
#include <sys/types.h>
#include <sys/stat.h>
#include <stdint.h>

__BEGIN_DECLS
typedef unsigned int mbi_socklen_t;
struct mbi_sockaddr { uint8_t sa_len; uint8_t sa_family; char sa_data[14]; };
struct mbi_sockaddr_un { uint8_t sun_len; uint8_t sun_family; char sun_path[104]; };
struct mbi_sockaddr_in { uint8_t sin_len; uint8_t sin_family; uint16_t sin_port; uint32_t sin_addr; char sin_zero[8]; };
#define MBI_AF_UNIX 1
#define MBI_AF_INET 2
#define MBI_SOCK_STREAM 1
#define MBI_SOL_SOCKET 0xffff
#define MBI_SO_REUSEADDR 0x0004
#define MBI_SO_NOSIGPIPE 0x1022
int socket(int domain, int type, int protocol);
int bind(int s, const struct mbi_sockaddr *addr, mbi_socklen_t len);
int listen(int s, int backlog);
int accept(int s, struct mbi_sockaddr *addr, mbi_socklen_t *len);
int setsockopt(int s, int level, int name, const void *val, mbi_socklen_t len);
void *dlsym(void *handle, const char *symbol);
const char *_dyld_get_image_name(uint32_t image_index);
#define MBI_RTLD_DEFAULT ((void *)-2)
__END_DECLS

@interface NSView (MacboxInspector)
- (NSRect)convertRect:(NSRect)rect toView:(NSView *)view;
- (NSString *)identifier;
- (BOOL)isHiddenOrHasHiddenAncestor;
@end

@interface NSObject (MacboxInspectorA11y)
/* NSAccessibility (10.10 protocol API). Darling's AppKit does not implement these on
 * NSView/NSControl (llvm-nm finds only stubs on NSAccessibilityElement and
 * -[NSWindow isAccessibilityElement]); the inspector uses them only when an app's own
 * classes implement them (checked with -respondsToSelector:). */
- (NSString *)accessibilityLabel;
- (NSString *)accessibilityIdentifier;
- (NSString *)accessibilityTitle;
- (id)accessibilityValue;
@end

@interface NSObject (MacboxInspectorPerform)
/* Exported by Darling's Foundation (llvm-nm: -[NSObject(NSThreadPerformAdditions)
 * performSelectorOnMainThread:withObject:waitUntilDone:modes:]). */
- (void)performSelectorOnMainThread:(SEL)aSelector withObject:(id)arg waitUntilDone:(BOOL)wait modes:(NSArray<NSString *> *)array;
@end

@interface NSObject (MacboxInspectorKVC)
- (id)valueForKey:(NSString *)key;
@end

#endif
