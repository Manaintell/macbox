/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * NSControl, NSButton and NSTextField.
 * NOTE: Darling's AppKit (verified with llvm-nm) does NOT implement the 10.12
 * conveniences +[NSButton buttonWithTitle:target:action:] or
 * +[NSTextField labelWithString:]; use -initWithFrame: plus setters. */
#ifndef _MACBOX_NSCONTROL_H
#define _MACBOX_NSCONTROL_H
#include <AppKit/NSView.h>
@class NSFont, NSColor, NSCell;
/* macOS values (differ from iOS's NSTextAlignment). */
typedef NS_ENUM(NSInteger, NSTextAlignment) {
    NSTextAlignmentLeft = 0, NSTextAlignmentRight = 1, NSTextAlignmentCenter = 2,
    NSTextAlignmentJustified = 3, NSTextAlignmentNatural = 4
};
typedef NSInteger NSControlStateValue;
static const NSControlStateValue NSControlStateValueMixed = -1;
static const NSControlStateValue NSControlStateValueOff = 0;
static const NSControlStateValue NSControlStateValueOn = 1;
#define NSOnState NSControlStateValueOn
#define NSOffState NSControlStateValueOff
typedef NS_ENUM(NSUInteger, NSButtonType) {
    NSButtonTypeMomentaryLight = 0, NSButtonTypePushOnPushOff = 1, NSButtonTypeToggle = 2,
    NSButtonTypeSwitch = 3, NSButtonTypeRadio = 4, NSButtonTypeMomentaryChange = 5,
    NSButtonTypeOnOff = 6, NSButtonTypeMomentaryPushIn = 7
};
#define NSMomentaryPushInButton NSButtonTypeMomentaryPushIn
#define NSSwitchButton NSButtonTypeSwitch
typedef NS_ENUM(NSUInteger, NSBezelStyle) {
    NSBezelStyleRounded = 1, NSBezelStyleRegularSquare = 2, NSBezelStyleDisclosure = 5,
    NSBezelStyleShadowlessSquare = 6, NSBezelStyleCircular = 7, NSBezelStyleTexturedSquare = 8,
    NSBezelStyleHelpButton = 9, NSBezelStyleSmallSquare = 10, NSBezelStyleTexturedRounded = 11,
    NSBezelStyleRoundRect = 12, NSBezelStyleRecessed = 13, NSBezelStyleRoundedDisclosure = 14,
    NSBezelStyleInline = 15
};
#define NSRoundedBezelStyle NSBezelStyleRounded

@interface NSControl : NSView
- (instancetype)initWithFrame:(NSRect)frameRect;
@property (weak) id target;
@property SEL action;
@property NSInteger tag;
@property (getter=isEnabled) BOOL enabled;
@property (copy) NSString *stringValue;
@property int intValue;
@property NSInteger integerValue;
@property float floatValue;
@property double doubleValue;
@property (copy) id objectValue;
@property (strong) NSFont *font;
@property NSTextAlignment alignment;
@property (strong) __kindof NSCell *cell;
- (void)sizeToFit;
- (BOOL)sendAction:(SEL)action to:(id)target;
- (void)performClick:(id)sender;
- (void)takeStringValueFrom:(id)sender;
@end

@interface NSButton : NSControl
@property (copy) NSString *title;
@property (copy) NSString *alternateTitle;
- (void)setButtonType:(NSButtonType)type;
@property NSBezelStyle bezelStyle;
@property (getter=isBordered) BOOL bordered;
@property (getter=isTransparent) BOOL transparent;
@property NSControlStateValue state;
@property BOOL allowsMixedState;
@property (copy) NSString *keyEquivalent;
@property NSEventModifierFlags keyEquivalentModifierMask;
- (void)highlight:(BOOL)flag;
@end

@interface NSTextField : NSControl
@property (copy) NSString *placeholderString;
@property (copy) NSColor *backgroundColor;
@property BOOL drawsBackground;
@property (copy) NSColor *textColor;
@property (getter=isBordered) BOOL bordered;
@property (getter=isBezeled) BOOL bezeled;
@property (getter=isEditable) BOOL editable;
@property (getter=isSelectable) BOOL selectable;
@property (weak) id delegate;
- (void)selectText:(id)sender;
@end

@interface NSSecureTextField : NSTextField
@end
#endif
