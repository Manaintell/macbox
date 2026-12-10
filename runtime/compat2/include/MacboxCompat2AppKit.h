/* macbox compat2 - declarations of the AppKit API that libMacboxCompat2.dylib makes work under
 * Darling and that the clean-room SDK (runtime/sdk/include) does not declare yet: view-based
 * NSTableView, NSTableCellView, NSTableRowView, and the NSDocument save API.
 * SPDX-License-Identifier: MIT OR Apache-2.0
 * Written from scratch for macbox from the public API documentation; no Apple header text.
 * All classes are exported by Darling's AppKit (NSTableCellView/NSTableRowView as stubs that
 * compat2 completes at run time). See runtime/compat2/INTEGRATION.md. */
#ifndef MACBOX_COMPAT2_APPKIT_H
#define MACBOX_COMPAT2_APPKIT_H
#import <AppKit/AppKit.h>

typedef NS_ENUM(NSInteger, NSBackgroundStyle) {
    NSBackgroundStyleNormal = 0,
    NSBackgroundStyleEmphasized = 1,
    NSBackgroundStyleRaised = 2,
    NSBackgroundStyleLowered = 3,
};

@interface NSTableCellView : NSView
@property (strong) id objectValue;
@property (strong) NSTextField *textField;
@property (strong) NSImageView *imageView;
@property NSBackgroundStyle backgroundStyle;
@property NSInteger rowSizeStyle;
@end

@interface NSTableRowView : NSView
@property (getter=isSelected) BOOL selected;
@property (getter=isEmphasized) BOOL emphasized;
@property (getter=isGroupRowStyle) BOOL groupRowStyle;
@property (copy) NSColor *backgroundColor;
@property (readonly) NSBackgroundStyle interiorBackgroundStyle;
@end

@interface NSTableView (MacboxCompat2)
- (__kindof NSView *)makeViewWithIdentifier:(NSUserInterfaceItemIdentifier)identifier owner:(id)owner;
- (__kindof NSView *)viewAtColumn:(NSInteger)column row:(NSInteger)row makeIfNecessary:(BOOL)makeIfNecessary;
- (NSTableRowView *)rowViewAtRow:(NSInteger)row makeIfNecessary:(BOOL)makeIfNecessary;
- (NSInteger)rowForView:(NSView *)view;
- (NSInteger)columnForView:(NSView *)view;
- (NSRect)frameOfCellAtColumn:(NSInteger)column row:(NSInteger)row;
@end

/* the delegate method that makes a table view-based */
@protocol MacboxCompat2ViewBasedTableDelegate <NSObject>
@optional
- (NSView *)tableView:(NSTableView *)tableView viewForTableColumn:(NSTableColumn *)tableColumn row:(NSInteger)row;
@end

/* NSDocument: Darling's AppKit has the class; only the API compat2 touches is declared. */
typedef NS_ENUM(NSUInteger, NSSaveOperationType) {
    NSSaveOperation = 0,
    NSSaveAsOperation = 1,
    NSSaveToOperation = 2,
    NSAutosaveInPlaceOperation = 4,
    NSAutosaveElsewhereOperation = 3,
};
typedef NS_ENUM(NSInteger, NSDocumentChangeType) {
    NSChangeDone = 0,
    NSChangeUndone = 1,
    NSChangeCleared = 2,
};
@interface NSDocument : NSObject
- (instancetype)init;
- (NSData *)dataOfType:(NSString *)typeName error:(NSError **)outError;
- (BOOL)readFromData:(NSData *)data ofType:(NSString *)typeName error:(NSError **)outError;
- (BOOL)saveToURL:(NSURL *)url ofType:(NSString *)typeName forSaveOperation:(NSSaveOperationType)saveOperation error:(NSError **)outError;
- (void)saveToURL:(NSURL *)url ofType:(NSString *)typeName forSaveOperation:(NSSaveOperationType)saveOperation
    completionHandler:(void (^)(NSError *errorOrNil))completionHandler;
- (void)autosaveWithImplicitCancellability:(BOOL)autosavingIsImplicitlyCancellable completionHandler:(void (^)(NSError *errorOrNil))completionHandler;
- (void)updateChangeCount:(NSDocumentChangeType)change;
@property (copy) NSURL *fileURL;
@property (copy) NSString *fileType;
@property (readonly, copy) NSString *displayName;
@property (getter=isDocumentEdited, readonly) BOOL documentEdited;
@end

#endif
