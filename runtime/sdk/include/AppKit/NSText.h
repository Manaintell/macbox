/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * NSText and NSTextView (basic plain-text use). */
#ifndef _MACBOX_NSTEXT_H
#define _MACBOX_NSTEXT_H
#include <AppKit/NSView.h>
#include <AppKit/NSControl.h>
@class NSFont, NSColor, NSTextStorage, NSTextContainer;
@interface NSText : NSView
@property (copy) NSString *string;
@property (getter=isEditable) BOOL editable;
@property (getter=isSelectable) BOOL selectable;
@property (getter=isRichText) BOOL richText;
@property (strong) NSFont *font;
@property (copy) NSColor *textColor;
@property (copy) NSColor *backgroundColor;
@property BOOL drawsBackground;
@property NSTextAlignment alignment;
@property (getter=isHorizontallyResizable) BOOL horizontallyResizable;
@property (getter=isVerticallyResizable) BOOL verticallyResizable;
@property NSSize minSize;
@property NSSize maxSize;
@property (weak) id delegate;
- (void)selectAll:(id)sender;
- (void)scrollRangeToVisible:(NSRange)range;
@end
@interface NSTextContainer : NSObject
@property NSSize containerSize;
@property BOOL widthTracksTextView;
@property BOOL heightTracksTextView;
@end
@interface NSTextView : NSText
- (instancetype)initWithFrame:(NSRect)frameRect;
@property (readonly, strong) NSTextContainer *textContainer;
@property (readonly, strong) NSTextStorage *textStorage;
- (void)insertText:(id)string;
@end
#endif
