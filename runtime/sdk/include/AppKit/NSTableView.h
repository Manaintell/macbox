/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * NSTableView (cell-based) and NSTableColumn.
 * Darling's NSTableView is Cocotron's cell-based table: it asks the data source
 * for -tableView:objectValueForTableColumn:row:. View-based tables
 * (-makeViewWithIdentifier:owner:, -tableView:viewForTableColumn:row:,
 * NSTableCellView) are not implemented, so they are not declared.
 * Enum values cross-checked against the headers in darling-cocotron
 * AppKit/include/AppKit. */
#ifndef _MACBOX_NSTABLEVIEW_H
#define _MACBOX_NSTABLEVIEW_H
#include <AppKit/NSControl.h>
@class NSTableView, NSTableColumn, NSTableHeaderView, NSIndexSet, NSSortDescriptor, NSColor, NSCell;
typedef NSString *NSUserInterfaceItemIdentifier;
typedef NS_OPTIONS(NSUInteger, NSTableViewGridLineStyle) {
    NSTableViewGridNone = 0, NSTableViewSolidVerticalGridLineMask = 1 << 0,
    NSTableViewSolidHorizontalGridLineMask = 1 << 1
};
typedef NS_ENUM(NSUInteger, NSTableViewColumnAutoresizingStyle) {
    NSTableViewNoColumnAutoresizing = 0, NSTableViewUniformColumnAutoresizingStyle = 1,
    NSTableViewSequentialColumnAutoresizingStyle = 2, NSTableViewReverseSequentialColumnAutoresizingStyle = 3,
    NSTableViewLastColumnOnlyAutoresizingStyle = 4, NSTableViewFirstColumnOnlyAutoresizingStyle = 5
};
typedef NS_ENUM(NSInteger, NSTableViewSelectionHighlightStyle) {
    NSTableViewSelectionHighlightStyleNone = -1, NSTableViewSelectionHighlightStyleRegular = 0,
    NSTableViewSelectionHighlightStyleSourceList = 1
};
typedef NS_OPTIONS(NSUInteger, NSTableViewAnimationOptions) {
    NSTableViewAnimationEffectNone = 0, NSTableViewAnimationEffectFade = 1, NSTableViewAnimationEffectGap = 2,
    NSTableViewAnimationSlideUp = 0x10, NSTableViewAnimationSlideDown = 0x20,
    NSTableViewAnimationSlideLeft = 0x30, NSTableViewAnimationSlideRight = 0x40
};
typedef NS_OPTIONS(NSUInteger, NSTableColumnResizingOptions) {
    NSTableColumnNoResizing = 0, NSTableColumnAutoresizingMask = 1 << 0, NSTableColumnUserResizingMask = 1 << 1
};
__BEGIN_DECLS
APPKIT_EXTERN NSNotificationName const NSTableViewSelectionDidChangeNotification;
__END_DECLS

@protocol NSTableViewDataSource <NSObject>
@optional
- (NSInteger)numberOfRowsInTableView:(NSTableView *)tableView;
- (id)tableView:(NSTableView *)tableView objectValueForTableColumn:(NSTableColumn *)tableColumn row:(NSInteger)row;
- (void)tableView:(NSTableView *)tableView setObjectValue:(id)object forTableColumn:(NSTableColumn *)tableColumn row:(NSInteger)row;
- (void)tableView:(NSTableView *)tableView sortDescriptorsDidChange:(NSArray<NSSortDescriptor *> *)oldDescriptors;
@end

@protocol NSTableViewDelegate <NSObject>
@optional
- (void)tableView:(NSTableView *)tableView willDisplayCell:(id)cell forTableColumn:(NSTableColumn *)tableColumn row:(NSInteger)row;
- (BOOL)tableView:(NSTableView *)tableView shouldSelectRow:(NSInteger)row;
- (BOOL)tableView:(NSTableView *)tableView shouldEditTableColumn:(NSTableColumn *)tableColumn row:(NSInteger)row;
- (void)tableViewSelectionDidChange:(NSNotification *)notification;
@end

@interface NSTableColumn : NSObject <NSCoding>
- (instancetype)initWithIdentifier:(NSUserInterfaceItemIdentifier)identifier;
@property (copy) NSUserInterfaceItemIdentifier identifier;
@property (weak) NSTableView *tableView;
@property CGFloat width;
@property CGFloat minWidth;
@property CGFloat maxWidth;
@property (copy) NSString *title; /* macbox compat: Darling stores it in headerCell only */
@property (strong) __kindof NSCell *headerCell;
@property (strong) __kindof NSCell *dataCell;
@property (getter=isEditable) BOOL editable;
@property NSTableColumnResizingOptions resizingMask;
@property (copy) NSSortDescriptor *sortDescriptorPrototype;
@end

@interface NSTableHeaderView : NSView
@property (assign) NSTableView *tableView;
@end

@interface NSTableView : NSControl
- (instancetype)initWithFrame:(NSRect)frameRect;
@property (weak) id<NSTableViewDataSource> dataSource;
@property (weak) id<NSTableViewDelegate> delegate;
@property (strong) NSTableHeaderView *headerView;
@property CGFloat rowHeight;
@property NSSize intercellSpacing;
@property BOOL usesAlternatingRowBackgroundColors;
@property (copy) NSColor *backgroundColor;
@property (copy) NSColor *gridColor;
@property NSTableViewGridLineStyle gridStyleMask;
@property NSTableViewSelectionHighlightStyle selectionHighlightStyle;
@property BOOL allowsMultipleSelection;
@property BOOL allowsEmptySelection;
@property (readonly, copy) NSArray<NSTableColumn *> *tableColumns;
@property (readonly) NSInteger numberOfColumns;
@property (readonly) NSInteger numberOfRows;
@property (readonly) NSInteger selectedRow;
@property (readonly) NSInteger selectedColumn;
@property (readonly) NSInteger numberOfSelectedRows;
@property (readonly, copy) NSIndexSet *selectedRowIndexes;
@property (readonly) NSInteger clickedRow;
@property SEL doubleAction;
@property (copy) NSArray<NSSortDescriptor *> *sortDescriptors;
- (void)addTableColumn:(NSTableColumn *)tableColumn;
- (void)removeTableColumn:(NSTableColumn *)tableColumn;
- (NSInteger)columnWithIdentifier:(NSUserInterfaceItemIdentifier)identifier;
- (NSTableColumn *)tableColumnWithIdentifier:(NSUserInterfaceItemIdentifier)identifier;
- (void)reloadData;
- (void)noteNumberOfRowsChanged;
- (void)selectRowIndexes:(NSIndexSet *)indexes byExtendingSelection:(BOOL)extend;
- (void)deselectRow:(NSInteger)row;
- (void)deselectAll:(id)sender;
- (BOOL)isRowSelected:(NSInteger)row;
- (void)scrollRowToVisible:(NSInteger)row;
- (NSRect)rectOfRow:(NSInteger)row;
- (NSInteger)rowAtPoint:(NSPoint)point;
- (void)sizeLastColumnToFit;
- (void)editColumn:(NSInteger)column row:(NSInteger)row withEvent:(NSEvent *)event select:(BOOL)select;
/* macbox compat: Darling has no incremental-update API. These reload the whole
 * table (no animation), which shows the same final state. */
- (void)reloadDataForRowIndexes:(NSIndexSet *)rowIndexes columnIndexes:(NSIndexSet *)columnIndexes;
- (void)insertRowsAtIndexes:(NSIndexSet *)indexes withAnimation:(NSTableViewAnimationOptions)animationOptions;
- (void)removeRowsAtIndexes:(NSIndexSet *)indexes withAnimation:(NSTableViewAnimationOptions)animationOptions;
- (void)beginUpdates;
- (void)endUpdates;
@end
#endif
