/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * NSControl, NSButton, NSTextField, NSSlider, NSProgressIndicator, NSPopUpButton,
 * NSSegmentedControl, NSImageView, NSBox.
 * Darling's AppKit (verified with llvm-nm) lacks the 10.12 convenience
 * constructors (+[NSButton buttonWithTitle:target:action:],
 * +[NSTextField labelWithString:], ...). They are declared here and implemented
 * by the macbox compat library (runtime/sdk/compat/MacboxCompatAppKit.m) on top
 * of -initWithFrame: and the setters Darling does have.
 * Enum values cross-checked (mechanically, by value) against the headers in
 * darling-cocotron AppKit/include/AppKit. */
#ifndef _MACBOX_NSCONTROL_H
#define _MACBOX_NSCONTROL_H
#include <AppKit/NSView.h>
@class NSFont, NSColor, NSCell, NSImage, NSFormatter, NSAttributedString, NSMenu, NSMenuItem;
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
typedef NS_ENUM(NSUInteger, NSControlSize) {
    NSControlSizeRegular = 0, NSControlSizeSmall = 1, NSControlSizeMini = 2, NSControlSizeLarge = 3
};
typedef NS_ENUM(NSUInteger, NSLineBreakMode) {
    NSLineBreakByWordWrapping = 0, NSLineBreakByCharWrapping = 1, NSLineBreakByClipping = 2,
    NSLineBreakByTruncatingHead = 3, NSLineBreakByTruncatingTail = 4, NSLineBreakByTruncatingMiddle = 5
};
typedef NS_ENUM(NSUInteger, NSCellImagePosition) {
    NSNoImage = 0, NSImageOnly = 1, NSImageLeft = 2, NSImageRight = 3, NSImageBelow = 4,
    NSImageAbove = 5, NSImageOverlaps = 6
};
typedef NS_ENUM(NSUInteger, NSImageScaling) {
    NSImageScaleProportionallyDown = 0, NSImageScaleAxesIndependently = 1, NSImageScaleNone = 2,
    NSImageScaleProportionallyUpOrDown = 3
};
typedef NS_ENUM(NSUInteger, NSImageAlignment) {
    NSImageAlignCenter = 0, NSImageAlignTop = 1, NSImageAlignTopLeft = 2, NSImageAlignTopRight = 3,
    NSImageAlignLeft = 4, NSImageAlignBottom = 5, NSImageAlignBottomLeft = 6,
    NSImageAlignBottomRight = 7, NSImageAlignRight = 8
};
typedef NS_ENUM(NSUInteger, NSImageFrameStyle) {
    NSImageFrameNone = 0, NSImageFramePhoto = 1, NSImageFrameGrayBezel = 2, NSImageFrameGroove = 3,
    NSImageFrameButton = 4
};

@interface NSCell : NSObject <NSCopying, NSCoding>
- (instancetype)initTextCell:(NSString *)string;
- (instancetype)initImageCell:(NSImage *)image;
@property (readonly) NSSize cellSize;
- (NSSize)cellSizeForBounds:(NSRect)rect;
@property (copy) NSString *stringValue;
@property (copy) id objectValue;
@property (strong) NSFont *font;
@property NSTextAlignment alignment;
@property NSLineBreakMode lineBreakMode;
@property BOOL wraps;
@property BOOL usesSingleLineMode;
@property (getter=isEditable) BOOL editable;
@property (getter=isSelectable) BOOL selectable;
@property (getter=isEnabled) BOOL enabled;
@property NSControlSize controlSize;
@end
@interface NSActionCell : NSCell
@end
@interface NSTextFieldCell : NSActionCell
@property (copy) NSColor *textColor;
@property (copy) NSColor *backgroundColor;
@property BOOL drawsBackground;
@property (copy) NSString *placeholderString;
@end
@interface NSButtonCell : NSActionCell
@end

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
@property (copy) NSAttributedString *attributedStringValue;
@property (strong) __kindof NSFormatter *formatter;
@property (getter=isContinuous) BOOL continuous;
@property NSLineBreakMode lineBreakMode;
@property BOOL usesSingleLineMode;
@property BOOL refusesFirstResponder;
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
@property (strong) NSImage *image;
@property NSCellImagePosition imagePosition;
@property (copy) NSAttributedString *attributedTitle;
@property BOOL showsBorderOnlyWhileMouseInside;
/* macbox compat (Darling lacks these 10.12 constructors). */
+ (instancetype)buttonWithTitle:(NSString *)title target:(id)target action:(SEL)action;
+ (instancetype)buttonWithImage:(NSImage *)image target:(id)target action:(SEL)action;
+ (instancetype)buttonWithTitle:(NSString *)title image:(NSImage *)image target:(id)target action:(SEL)action;
+ (instancetype)checkboxWithTitle:(NSString *)title target:(id)target action:(SEL)action;
+ (instancetype)radioButtonWithTitle:(NSString *)title target:(id)target action:(SEL)action;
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
@property NSInteger maximumNumberOfLines;
@property CGFloat preferredMaxLayoutWidth;
/* macbox compat (Darling lacks these 10.12 constructors). */
+ (instancetype)labelWithString:(NSString *)stringValue;
+ (instancetype)wrappingLabelWithString:(NSString *)stringValue;
+ (instancetype)labelWithAttributedString:(NSAttributedString *)attributedStringValue;
+ (instancetype)textFieldWithString:(NSString *)stringValue;
@end

@interface NSSecureTextField : NSTextField
@end

@interface NSSlider : NSControl
@property double minValue;
@property double maxValue;
@property NSInteger numberOfTickMarks;
@property BOOL allowsTickMarkValuesOnly;
@property (readonly, getter=isVertical) BOOL vertical;
/* macbox compat */
+ (instancetype)sliderWithTarget:(id)target action:(SEL)action;
+ (instancetype)sliderWithValue:(double)value minValue:(double)minValue maxValue:(double)maxValue target:(id)target action:(SEL)action;
@end

typedef NS_ENUM(NSUInteger, NSProgressIndicatorStyle) {
    NSProgressIndicatorStyleBar = 0, NSProgressIndicatorStyleSpinning = 1
};
#define NSProgressIndicatorBarStyle NSProgressIndicatorStyleBar
#define NSProgressIndicatorSpinningStyle NSProgressIndicatorStyleSpinning
@interface NSProgressIndicator : NSView
@property double doubleValue;
@property double minValue;
@property double maxValue;
@property (getter=isIndeterminate) BOOL indeterminate;
@property NSProgressIndicatorStyle style;
@property NSControlSize controlSize;
@property BOOL usesThreadedAnimation;
@property (getter=isDisplayedWhenStopped) BOOL displayedWhenStopped;
- (void)incrementBy:(double)delta;
- (void)startAnimation:(id)sender;
- (void)stopAnimation:(id)sender;
@end

@interface NSPopUpButton : NSButton
- (instancetype)initWithFrame:(NSRect)buttonFrame pullsDown:(BOOL)flag;
@property BOOL pullsDown;
- (void)addItemWithTitle:(NSString *)title;
- (void)addItemsWithTitles:(NSArray<NSString *> *)itemTitles;
- (void)removeAllItems;
- (void)selectItemAtIndex:(NSInteger)index;
- (void)selectItemWithTitle:(NSString *)title;
@property (readonly) NSInteger indexOfSelectedItem;
@property (readonly, strong) NSMenuItem *selectedItem;
@property (readonly, copy) NSString *titleOfSelectedItem;
@property (readonly) NSInteger numberOfItems;
@property (readonly, copy) NSArray<NSString *> *itemTitles;
- (NSMenuItem *)itemAtIndex:(NSInteger)index;
@end

typedef NS_ENUM(NSUInteger, NSSegmentSwitchTracking) {
    NSSegmentSwitchTrackingSelectOne = 0, NSSegmentSwitchTrackingSelectAny = 1,
    NSSegmentSwitchTrackingMomentary = 2
};
@interface NSSegmentedControl : NSControl
@property NSInteger segmentCount;
@property NSInteger selectedSegment;
- (void)setLabel:(NSString *)label forSegment:(NSInteger)segment;
- (NSString *)labelForSegment:(NSInteger)segment;
- (void)setWidth:(CGFloat)width forSegment:(NSInteger)segment;
@end

@interface NSImageView : NSControl
@property (strong) NSImage *image;
@property NSImageScaling imageScaling;
@property NSImageAlignment imageAlignment;
@property NSImageFrameStyle imageFrameStyle;
@property (getter=isEditable) BOOL editable;
@property BOOL animates;
/* macbox compat */
+ (instancetype)imageViewWithImage:(NSImage *)image;
@end

typedef NS_ENUM(NSUInteger, NSBoxType) {
    NSBoxPrimary = 0, NSBoxSeparator = 2, NSBoxCustom = 4
};
typedef NS_ENUM(NSUInteger, NSTitlePosition) {
    NSNoTitle = 0, NSAboveTop = 1, NSAtTop = 2, NSBelowTop = 3, NSAboveBottom = 4,
    NSAtBottom = 5, NSBelowBottom = 6
};
@interface NSBox : NSView
@property NSBoxType boxType;
@property (copy) NSString *title;
@property NSTitlePosition titlePosition;
@property (strong) __kindof NSView *contentView;
@property NSSize contentViewMargins;
@property (copy) NSColor *fillColor;
@property (copy) NSColor *borderColor;
@property CGFloat cornerRadius;
@end
#endif
