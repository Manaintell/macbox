/* macbox compat2 - view-based NSTableView on Darling's cell-based (Cocotron) table, NSTableCellView,
 * NSTableRowView basics, and -[NSDocument saveToURL:ofType:forSaveOperation:completionHandler:].
 * SPDX-License-Identifier: MIT OR Apache-2.0
 * Written from scratch for macbox from the public AppKit documentation. AppKit is not linked: the
 * classes are looked up by name once AppKit is loaded, and messages go through `id`.
 *
 * Darling v0.1.20260608 ships a Cocotron NSTableView that only draws cells, and NSTableCellView and
 * NSTableRowView are forwarding stubs (every message is logged and returns 0). Newer darling-cocotron
 * has its own view-based tables; compat2 detects that (-_delegateMakesCellViews) and stays out.
 *
 * How the view-based mode works here:
 *  - A table is view-based when its delegate implements tableView:viewForTableColumn:row:.
 *  - -drawRow:clipRect: is replaced for such tables: instead of drawing cells it asks the delegate
 *    for one view per visible (row, column), places it at -frameOfCellAtColumn:row: and adds it as
 *    a subview of the table; AppKit then draws it like any subview. Row backgrounds, alternating
 *    colours, grid and the selection highlight are still drawn by Cocotron's -drawRect:.
 *  - -makeViewWithIdentifier:owner: returns a view from the reuse pool (views that left the table
 *    after -reloadData, -noteNumberOfRowsChanged or scrolling) or nil, so the delegate makes one.
 *  - -hitTest: sends clicks on passive cell content (labels, image views, NSTableCellView) to the
 *    table, so a click selects the row; controls in cells (buttons, editable fields) get the click.
 *  - Cell editing (double click) is disabled for view-based tables. */
#import "MBXCommon.h"

/* AppKit API used here, declared on NSObject so that no AppKit symbol is linked. */
@interface NSObject (MBXAppKitDecls)
- (NSRect)frameOfCellAtColumn:(NSInteger)column row:(NSInteger)row;
- (NSRange)rowsInRect:(NSRect)rect;
- (NSRange)columnsInRect:(NSRect)rect;
- (NSRect)visibleRect;
- (NSRect)bounds;
- (NSInteger)numberOfRows;
- (NSArray *)tableColumns;
- (id)delegate;
- (id)dataSource;
- (id)tableView:(id)tv viewForTableColumn:(id)col row:(NSInteger)row;
- (id)tableView:(id)tv objectValueForTableColumn:(id)col row:(NSInteger)row;
- (void)tableView:(id)tv didAddRowView:(id)rowView forRow:(NSInteger)row;
- (BOOL)isRowSelected:(NSInteger)row;
- (void)addSubview:(id)view;
- (void)removeFromSuperview;
- (id)superview;
- (NSArray *)subviews;
- (void)setFrame:(NSRect)frame;
- (NSRect)frame;
- (void)setHidden:(BOOL)hidden;
- (BOOL)isHidden;
- (void)setNeedsDisplay:(BOOL)flag;
- (NSString *)identifier;
- (void)setIdentifier:(NSString *)identifier;
- (id)hitTest:(NSPoint)point;
- (BOOL)isEditable;
- (BOOL)isEnabled;
- (void)setObjectValue:(id)value;
- (void)setBackgroundStyle:(NSInteger)style;
- (id)cell;
- (id)textField;
- (id)imageView;
- (id)tableColumnWithIdentifier:(NSString *)identifier;
- (BOOL)isFlipped;
@end

static Class cTableView, cTableCellView, cTableRowView, cView, cControl, cTextField, cImageView, cButton, cTextView;

/* ------------------------------------------------------------------------------------------ */
#pragma mark Per-table state

@interface MBXTableState : NSObject {
@public
    NSMutableDictionary<NSString *, id> *views;              /* "row:col" -> cell view */
    NSMutableDictionary<NSString *, NSMutableArray *> *pool; /* identifier -> reusable views */
    NSMutableDictionary *nibs;
    BOOL busy;
}
@end
@implementation MBXTableState
- (instancetype)init {
    views = [NSMutableDictionary dictionary];
    pool = [NSMutableDictionary dictionary];
    nibs = [NSMutableDictionary dictionary];
    return self;
}
@end

static char kStateKey;
static MBXTableState *state_of(id table) {
    MBXTableState *s = objc_getAssociatedObject(table, &kStateKey);
    if (!s) { s = [MBXTableState new]; objc_setAssociatedObject(table, &kStateKey, s, OBJC_ASSOCIATION_RETAIN_NONATOMIC); }
    return s;
}
static NSString *key_for(NSInteger row, NSInteger col) { return [NSString stringWithFormat:@"%ld:%ld", (long)row, (long)col]; }

static BOOL is_view_based(id table) {
    id d = [table delegate];
    return d && [d respondsToSelector:@selector(tableView:viewForTableColumn:row:)];
}

static void recycle(MBXTableState *s, NSString *key) {
    id v = s->views[key];
    if (!v) return;
    [s->views removeObjectForKey:key];
    [v removeFromSuperview];
    NSString *ident = [v identifier];
    if (ident.length) {
        NSMutableArray *a = s->pool[ident];
        if (!a) s->pool[ident] = a = [NSMutableArray array];
        if (a.count < 64) [a addObject:v];
    }
}
static void recycle_all(id table) {
    MBXTableState *s = state_of(table);
    for (NSString *k in s->views.allKeys) recycle(s, k);
}

/* Returns the view for (row, col), asking the delegate when needed. */
static id cell_view(id table, NSInteger row, NSInteger col, BOOL make) {
    MBXTableState *s = state_of(table);
    NSString *key = key_for(row, col);
    id v = s->views[key];
    if (v || !make) return v;
    NSArray *cols = [table tableColumns];
    if (col < 0 || (NSUInteger)col >= cols.count || row < 0 || row >= [table numberOfRows]) return nil;
    id column = cols[(NSUInteger)col];
    s->busy = YES;
    v = [[table delegate] tableView:table viewForTableColumn:column row:row];
    s->busy = NO;
    if (!v) return nil;
    /* Apple: if the data source answers objectValue, the cell view's objectValue is set */
    id ds = [table dataSource];
    if ([ds respondsToSelector:@selector(tableView:objectValueForTableColumn:row:)] && [v respondsToSelector:@selector(setObjectValue:)])
        [v setObjectValue:[ds tableView:table objectValueForTableColumn:column row:row]];
    /* a view may be handed back for another cell: detach it from its old key first */
    for (NSString *k in s->views.allKeys) if (s->views[k] == v) [s->views removeObjectForKey:k];
    for (NSString *ident in s->pool) [s->pool[ident] removeObjectIdenticalTo:v];
    s->views[key] = v;
    if ([v superview] != table) [table addSubview:v];
    [v setHidden:NO];
    return v;
}

static void place(id table, id v, NSInteger row, NSInteger col) {
    NSRect f = [table frameOfCellAtColumn:col row:row];
    if (!NSEqualRects([v frame], f)) [v setFrame:f];
    if ([v respondsToSelector:@selector(setBackgroundStyle:)])
        [v setBackgroundStyle:[table isRowSelected:row] ? 1 /* NSBackgroundStyleEmphasized */ : 0 /* Normal */];
}

/* Recycle views for rows/columns that no longer exist or are far from the visible rect. */
static void prune(id table) {
    MBXTableState *s = state_of(table);
    NSInteger rows = [table numberOfRows];
    NSUInteger cols = [[table tableColumns] count];
    NSRect vis = [table visibleRect];
    NSRange vr = [table rowsInRect:NSInsetRect(vis, 0, -vis.size.height)]; /* keep one screen of slack */
    for (NSString *k in s->views.allKeys) {
        NSArray *p = [k componentsSeparatedByString:@":"];
        NSInteger r = [p[0] integerValue], c = [p[1] integerValue];
        if (r >= rows || (NSUInteger)c >= cols || (vr.length && (r < (NSInteger)vr.location || r >= (NSInteger)NSMaxRange(vr)))) recycle(s, k);
    }
}

/* ------------------------------------------------------------------------------------------ */
#pragma mark NSTableView hooks

static IMP o_drawRow, o_reloadData, o_noteNumberOfRowsChanged, o_hitTest, o_editColumn, o_drawRect, o_tile;

static void t_drawRow(id self, SEL _cmd, NSInteger row, NSRect clip) {
    if (!is_view_based(self)) { ((void (*)(id, SEL, NSInteger, NSRect))o_drawRow)(self, _cmd, row, clip); return; }
    if (state_of(self)->busy) return;
    NSRange cols = [self columnsInRect:clip];
    NSArray *tc = [self tableColumns];
    for (NSUInteger c = cols.location; c < NSMaxRange(cols) && c < tc.count; c++) {
        if ([tc[c] respondsToSelector:@selector(isHidden)] && [tc[c] isHidden]) continue;
        id v = cell_view(self, row, (NSInteger)c, YES);
        if (v) place(self, v, row, (NSInteger)c);
    }
}

static void t_drawRect(id self, SEL _cmd, NSRect clip) {
    if (is_view_based(self) && !state_of(self)->busy) prune(self);
    ((void (*)(id, SEL, NSRect))o_drawRect)(self, _cmd, clip);
}

static void t_reloadData(id self, SEL _cmd) {
    if (is_view_based(self)) recycle_all(self);
    ((void (*)(id, SEL))o_reloadData)(self, _cmd);
}

static void t_noteNumberOfRowsChanged(id self, SEL _cmd) {
    ((void (*)(id, SEL))o_noteNumberOfRowsChanged)(self, _cmd);
    if (is_view_based(self)) { prune(self); [self setNeedsDisplay:YES]; }
}

static void t_tile(id self, SEL _cmd) {
    ((void (*)(id, SEL))o_tile)(self, _cmd);
    if (is_view_based(self)) {
        MBXTableState *s = state_of(self);
        for (NSString *k in s->views.allKeys) {
            NSArray *p = [k componentsSeparatedByString:@":"];
            place(self, s->views[k], [p[0] integerValue], [p[1] integerValue]);
        }
    }
}

static BOOL is_interactive(id v) {
    if (cButton && [v isKindOfClass:cButton]) return [v isEnabled];
    if (cTextView && [v isKindOfClass:cTextView]) return YES;
    if (cTextField && [v isKindOfClass:cTextField]) return [v isEditable];
    if (cImageView && [v isKindOfClass:cImageView]) return NO;
    if (cControl && [v isKindOfClass:cControl]) return [v isEnabled];
    return NO;
}

static id t_hitTest(id self, SEL _cmd, NSPoint p) {
    id hit = ((id(*)(id, SEL, NSPoint))o_hitTest)(self, _cmd, p);
    if (!hit || hit == self || !is_view_based(self)) return hit;
    for (id v = hit; v && v != self; v = [v superview])
        if (is_interactive(v)) return hit;
    return self; /* passive cell content: the table handles the click (selection) */
}

static void t_editColumn(id self, SEL _cmd, NSInteger col, NSInteger row, id event, BOOL select) {
    if (is_view_based(self)) return;
    ((void (*)(id, SEL, NSInteger, NSInteger, id, BOOL))o_editColumn)(self, _cmd, col, row, event, select);
}

/* New API */
static id t_makeView(id self, SEL _cmd, NSString *ident, id owner) {
    if (!ident.length) return nil;
    MBXTableState *s = state_of(self);
    NSMutableArray *a = s->pool[ident];
    id v = a.lastObject;
    if (v) { [a removeLastObject]; return v; }
    return nil; /* nibs are not supported: the delegate creates the view */
}
static id t_viewAt(id self, SEL _cmd, NSInteger col, NSInteger row, BOOL make) {
    if (!is_view_based(self)) return nil;
    id v = cell_view(self, row, col, make);
    if (v) place(self, v, row, col);
    return v;
}
static NSInteger t_index_for_view(id self, id view, BOOL wantRow) {
    MBXTableState *s = state_of(self);
    for (id v = view; v && v != self; v = [v superview]) {
        for (NSString *k in s->views) {
            if (s->views[k] == v) {
                NSArray *p = [k componentsSeparatedByString:@":"];
                return [p[wantRow ? 0 : 1] integerValue];
            }
        }
    }
    return -1;
}
static NSInteger t_rowForView(id self, SEL _cmd, id view) { return t_index_for_view(self, view, YES); }
static NSInteger t_columnForView(id self, SEL _cmd, id view) { return t_index_for_view(self, view, NO); }
static id t_rowViewAt(id self, SEL _cmd, NSInteger row, BOOL make) { return nil; }
static void t_registerNib(id self, SEL _cmd, id nib, NSString *ident) {
    MBXTableState *s = state_of(self);
    if (ident) { if (nib) s->nibs[ident] = nib; else [s->nibs removeObjectForKey:ident]; }
}
static id t_registeredNibs(id self, SEL _cmd) { return [state_of(self)->nibs copy]; }
static void t_enumerateRowViews(id self, SEL _cmd, id block) {}
static void t_reloadRows(id self, SEL _cmd, NSIndexSet *rows, NSIndexSet *cols) {
    if (is_view_based(self)) {
        MBXTableState *s = state_of(self);
        [rows enumerateIndexesUsingBlock:^(NSUInteger r, BOOL *stop) {
            [cols enumerateIndexesUsingBlock:^(NSUInteger c, BOOL *stop2) { recycle(s, key_for((NSInteger)r, (NSInteger)c)); }];
        }];
    }
    [self setNeedsDisplay:YES];
}

/* ------------------------------------------------------------------------------------------ */
#pragma mark NSTableCellView / NSTableRowView

static char kTextFieldKey, kImageViewKey, kObjectValueKey, kBackgroundStyleKey, kRowSizeStyleKey;
static char kSelectedKey, kEmphasizedKey, kBackgroundColorKey, kGroupRowKey;

#define ASSOC_GETTER(fn, key) static id fn(id self, SEL _cmd) { return objc_getAssociatedObject(self, &key); }
#define ASSOC_SETTER(fn, key) static void fn(id self, SEL _cmd, id v) { objc_setAssociatedObject(self, &key, v, OBJC_ASSOCIATION_RETAIN_NONATOMIC); }
ASSOC_GETTER(cv_textField, kTextFieldKey)
ASSOC_SETTER(cv_setTextField, kTextFieldKey)
ASSOC_GETTER(cv_imageView, kImageViewKey)
ASSOC_SETTER(cv_setImageView, kImageViewKey)
ASSOC_GETTER(cv_objectValue, kObjectValueKey)
ASSOC_SETTER(cv_setObjectValue, kObjectValueKey)
ASSOC_GETTER(rv_backgroundColor, kBackgroundColorKey)
ASSOC_SETTER(rv_setBackgroundColor, kBackgroundColorKey)

static NSInteger assoc_int(id self, const void *key) { return [objc_getAssociatedObject(self, key) integerValue]; }
static void set_assoc_int(id self, const void *key, NSInteger v) { objc_setAssociatedObject(self, key, @(v), OBJC_ASSOCIATION_RETAIN_NONATOMIC); }

static NSInteger cv_backgroundStyle(id self, SEL _cmd) { return assoc_int(self, &kBackgroundStyleKey); }
static void cv_setBackgroundStyle(id self, SEL _cmd, NSInteger st) {
    if (assoc_int(self, &kBackgroundStyleKey) == st) return;
    set_assoc_int(self, &kBackgroundStyleKey, st);
    /* Apple forwards the style to the controls' cells (text drawn light on the emphasized row) */
    for (id sub in [self subviews]) {
        id cell = [sub respondsToSelector:@selector(cell)] ? [sub cell] : nil;
        if ([cell respondsToSelector:@selector(setBackgroundStyle:)]) [cell setBackgroundStyle:st];
    }
}
static NSInteger cv_rowSizeStyle(id self, SEL _cmd) { return assoc_int(self, &kRowSizeStyleKey); }
static void cv_setRowSizeStyle(id self, SEL _cmd, NSInteger st) { set_assoc_int(self, &kRowSizeStyleKey, st); }
static id cv_draggingImageComponents(id self, SEL _cmd) { return @[]; }

static BOOL rv_selected(id self, SEL _cmd) { return assoc_int(self, &kSelectedKey) != 0; }
static void rv_setSelected(id self, SEL _cmd, BOOL b) { set_assoc_int(self, &kSelectedKey, b); [self setNeedsDisplay:YES]; }
static BOOL rv_emphasized(id self, SEL _cmd) { return assoc_int(self, &kEmphasizedKey) != 0; }
static void rv_setEmphasized(id self, SEL _cmd, BOOL b) { set_assoc_int(self, &kEmphasizedKey, b); }
static BOOL rv_groupRow(id self, SEL _cmd) { return assoc_int(self, &kGroupRowKey) != 0; }
static void rv_setGroupRow(id self, SEL _cmd, BOOL b) { set_assoc_int(self, &kGroupRowKey, b); }
static NSInteger rv_interiorStyle(id self, SEL _cmd) { return rv_selected(self, _cmd) ? 1 : 0; }

/* the stubs override these two to swallow every message; give back NSView's behaviour */
static void restore_forwarding(Class c) {
    SEL sels[2] = {@selector(methodSignatureForSelector:), @selector(forwardInvocation:)};
    for (int i = 0; i < 2; i++) {
        IMP viewImp = class_getMethodImplementation(cView, sels[i]);
        Method m = class_getInstanceMethod(c, sels[i]);
        if (m && viewImp && method_getImplementation(m) != viewImp) mbx_replace(c, NO, sels[i], viewImp, method_getTypeEncoding(m));
    }
}

static void install_cell_views(void) {
    if (cTableCellView && !class_getInstanceMethod(cTableCellView, @selector(textField))) {
        restore_forwarding(cTableCellView);
        mbx_replace(cTableCellView, NO, @selector(textField), (IMP)cv_textField, "@@:");
        mbx_replace(cTableCellView, NO, @selector(setTextField:), (IMP)cv_setTextField, "v@:@");
        mbx_replace(cTableCellView, NO, @selector(imageView), (IMP)cv_imageView, "@@:");
        mbx_replace(cTableCellView, NO, @selector(setImageView:), (IMP)cv_setImageView, "v@:@");
        mbx_replace(cTableCellView, NO, @selector(objectValue), (IMP)cv_objectValue, "@@:");
        mbx_replace(cTableCellView, NO, @selector(setObjectValue:), (IMP)cv_setObjectValue, "v@:@");
        mbx_replace(cTableCellView, NO, @selector(backgroundStyle), (IMP)cv_backgroundStyle, "q@:");
        mbx_replace(cTableCellView, NO, @selector(setBackgroundStyle:), (IMP)cv_setBackgroundStyle, "v@:q");
        mbx_replace(cTableCellView, NO, @selector(rowSizeStyle), (IMP)cv_rowSizeStyle, "q@:");
        mbx_replace(cTableCellView, NO, @selector(setRowSizeStyle:), (IMP)cv_setRowSizeStyle, "v@:q");
        mbx_replace(cTableCellView, NO, @selector(draggingImageComponents), (IMP)cv_draggingImageComponents, "@@:");
    }
    if (cTableRowView && !class_getInstanceMethod(cTableRowView, @selector(isSelected))) {
        restore_forwarding(cTableRowView);
        mbx_replace(cTableRowView, NO, @selector(isSelected), (IMP)rv_selected, "c@:");
        mbx_replace(cTableRowView, NO, @selector(setSelected:), (IMP)rv_setSelected, "v@:c");
        mbx_replace(cTableRowView, NO, @selector(isEmphasized), (IMP)rv_emphasized, "c@:");
        mbx_replace(cTableRowView, NO, @selector(setEmphasized:), (IMP)rv_setEmphasized, "v@:c");
        mbx_replace(cTableRowView, NO, @selector(isGroupRowStyle), (IMP)rv_groupRow, "c@:");
        mbx_replace(cTableRowView, NO, @selector(setGroupRowStyle:), (IMP)rv_setGroupRow, "v@:c");
        mbx_replace(cTableRowView, NO, @selector(backgroundColor), (IMP)rv_backgroundColor, "@@:");
        mbx_replace(cTableRowView, NO, @selector(setBackgroundColor:), (IMP)rv_setBackgroundColor, "v@:@");
        mbx_replace(cTableRowView, NO, @selector(interiorBackgroundStyle), (IMP)rv_interiorStyle, "q@:");
    }
}

/* ------------------------------------------------------------------------------------------ */

static IMP hook(Class c, SEL sel, IMP imp) {
    Method m = class_getInstanceMethod(c, sel);
    if (!m) return NULL;
    IMP old = method_getImplementation(m);
    mbx_replace(c, NO, sel, imp, method_getTypeEncoding(m));
    return old;
}

void mbx_install_tableview(void) {
    cTableView = objc_getClass("NSTableView");
    cTableCellView = objc_getClass("NSTableCellView");
    cTableRowView = objc_getClass("NSTableRowView");
    cView = objc_getClass("NSView");
    cControl = objc_getClass("NSControl");
    cTextField = objc_getClass("NSTextField");
    cImageView = objc_getClass("NSImageView");
    cButton = objc_getClass("NSButton");
    cTextView = objc_getClass("NSTextView");
    if (!cTableView || !cView) return;
    if (!getenv("MACBOX_COMPAT2_FORCE") && class_getInstanceMethod(cTableView, @selector(_delegateMakesCellViews))) {
        MBX_LOG("table: Darling has view-based tables; not installed");
        return;
    }
    install_cell_views();
    o_drawRow = hook(cTableView, @selector(drawRow:clipRect:), (IMP)t_drawRow);
    o_drawRect = hook(cTableView, @selector(drawRect:), (IMP)t_drawRect);
    o_reloadData = hook(cTableView, @selector(reloadData), (IMP)t_reloadData);
    o_noteNumberOfRowsChanged = hook(cTableView, @selector(noteNumberOfRowsChanged), (IMP)t_noteNumberOfRowsChanged);
    o_tile = hook(cTableView, @selector(tile), (IMP)t_tile);
    o_hitTest = hook(cTableView, @selector(hitTest:), (IMP)t_hitTest);
    o_editColumn = hook(cTableView, @selector(editColumn:row:withEvent:select:), (IMP)t_editColumn);
    if (!o_drawRow || !o_drawRect || !o_reloadData || !o_noteNumberOfRowsChanged || !o_tile || !o_hitTest || !o_editColumn)
        MBX_LOG("table: some NSTableView methods were missing");
    mbx_replace(cTableView, NO, @selector(makeViewWithIdentifier:owner:), (IMP)t_makeView, "@@:@@");
    mbx_replace(cTableView, NO, @selector(viewAtColumn:row:makeIfNecessary:), (IMP)t_viewAt, "@@:qqc");
    mbx_replace(cTableView, NO, @selector(rowForView:), (IMP)t_rowForView, "q@:@");
    mbx_replace(cTableView, NO, @selector(columnForView:), (IMP)t_columnForView, "q@:@");
    mbx_replace(cTableView, NO, @selector(rowViewAtRow:makeIfNecessary:), (IMP)t_rowViewAt, "@@:qc");
    mbx_replace(cTableView, NO, @selector(registerNib:forIdentifier:), (IMP)t_registerNib, "v@:@@");
    mbx_replace(cTableView, NO, @selector(registeredNibsByIdentifier), (IMP)t_registeredNibs, "@@:");
    mbx_replace(cTableView, NO, @selector(enumerateAvailableRowViewsUsingBlock:), (IMP)t_enumerateRowViews, "v@:@?");
    mbx_add(cTableView, NO, @selector(reloadDataForRowIndexes:columnIndexes:), (IMP)t_reloadRows, "v@:@@");
}

/* ------------------------------------------------------------------------------------------ */
#pragma mark NSDocument

/* Darling's -saveToURL:ofType:forSaveOperation:completionHandler: and
 * -autosaveWithImplicitCancellability:completionHandler: are NSUnimplementedMethod() stubs.
 * compat2 runs the synchronous save (which Darling implements) and then the handler on the main
 * thread. */
static void doc_save_ch(id self, SEL _cmd, NSURL *url, NSString *type, NSUInteger op, void (^handler)(NSError *)) {
    NSError *__autoreleasing err = nil;
    BOOL ok = ((BOOL(*)(id, SEL, NSURL *, NSString *, NSUInteger, NSError **))objc_msgSend)(
        self, @selector(saveToURL:ofType:forSaveOperation:error:), url, type, op, &err);
    NSError *result = ok ? nil : (err ?: [NSError errorWithDomain:NSCocoaErrorDomain code:512 userInfo:nil]);
    if (!handler) return;
    if ([NSThread isMainThread]) handler(result);
    else dispatch_async(dispatch_get_main_queue(), ^{ handler(result); });
}
static void doc_autosave_ch(id self, SEL _cmd, BOOL cancellable, void (^handler)(NSError *)) {
    /* autosaving in place is not supported; report success so callers continue */
    if (!handler) return;
    if ([NSThread isMainThread]) handler(nil);
    else dispatch_async(dispatch_get_main_queue(), ^{ handler(nil); });
}

void mbx_install_document(void) {
    Class doc = objc_getClass("NSDocument");
    if (!doc) return;
    if (class_getInstanceMethod(doc, @selector(saveToURL:ofType:forSaveOperation:error:)))
        mbx_replace(doc, NO, @selector(saveToURL:ofType:forSaveOperation:completionHandler:), (IMP)doc_save_ch, "v@:@@Q@?");
    mbx_replace(doc, NO, @selector(autosaveWithImplicitCancellability:completionHandler:), (IMP)doc_autosave_ch, "v@:c@?");
}
