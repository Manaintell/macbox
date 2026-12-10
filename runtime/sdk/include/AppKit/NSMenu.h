/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0 */
#ifndef _MACBOX_NSMENU_H
#define _MACBOX_NSMENU_H
#include <AppKit/AppKitDefines.h>
#include <AppKit/NSEvent.h>
@class NSMenuItem;
@interface NSMenu : NSObject <NSCopying, NSCoding>
- (instancetype)initWithTitle:(NSString *)title;
@property (copy) NSString *title;
@property (readonly) NSInteger numberOfItems;
@property (readonly, copy) NSArray<NSMenuItem *> *itemArray;
- (void)addItem:(NSMenuItem *)newItem;
- (void)insertItem:(NSMenuItem *)newItem atIndex:(NSInteger)index;
- (NSMenuItem *)addItemWithTitle:(NSString *)string action:(SEL)selector keyEquivalent:(NSString *)charCode;
- (void)removeItem:(NSMenuItem *)item;
- (void)removeItemAtIndex:(NSInteger)index;
- (NSMenuItem *)itemAtIndex:(NSInteger)index;
- (NSMenuItem *)itemWithTitle:(NSString *)title;
- (void)setSubmenu:(NSMenu *)menu forItem:(NSMenuItem *)item;
@property BOOL autoenablesItems;
@end
@interface NSMenuItem : NSObject <NSCopying, NSCoding>
+ (NSMenuItem *)separatorItem;
- (instancetype)initWithTitle:(NSString *)string action:(SEL)selector keyEquivalent:(NSString *)charCode;
@property (copy) NSString *title;
@property (strong) NSMenu *submenu;
@property (copy) NSString *keyEquivalent;
@property NSEventModifierFlags keyEquivalentModifierMask;
@property (weak) id target;
@property SEL action;
@property NSInteger tag;
@property (getter=isEnabled) BOOL enabled;
@property NSInteger state;
@property (readonly) BOOL isSeparatorItem;
@property (strong) id representedObject;
@end
#endif
