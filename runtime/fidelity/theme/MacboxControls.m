/* MacboxControls.m - round 2 of the macbox AppKit layer: scrollers, scroll views, tables, tab
 * views, alerts, menus, window corners, and the input fixes found after round 1 (X server click
 * time, Cmd key equivalents, minimize without a window manager, field editor scrolling, the field
 * bezel outside the frame).
 * SPDX-License-Identifier: MIT OR Apache-2.0
 *
 * Not compiled on its own: theme/MacboxTheme.m #includes it (it uses that file's helpers:
 * isDark(), LD()/TL() colours, fillRound(), replace(), drawText(), ...). install_round2_fixes()
 * and install_round2_theme() are called from MacboxTheme.m's constructor.
 * Every value marked "ref" was measured from runtime/fidelity/reference/<app>-<appearance>.png
 * (macOS 26.7.1); see README.md "Round 2".
 */

/* ------------------------------------------------------------------------- declarations */
@interface NSObject (MacboxRound2Decls)
- (id)platformWindow;
- (BOOL)isFieldEditor;
- (NSRange)selectedRange;
- (void)scrollRangeToVisible:(NSRange)r;
- (void)setKeyEquivalentModifierMask:(NSUInteger)m;
- (id)documentView;
- (NSInteger)borderType;
- (BOOL)drawsBackground;
- (NSColor *)backgroundColor;
- (NSRect)rectForPart:(NSInteger)part;
- (void)setArrowsPosition:(NSInteger)p;
- (NSInteger)numberOfRows;
- (BOOL)isRowSelected:(NSInteger)row;
- (NSRect)rectOfRow:(NSInteger)row;
- (void)setRowHeight:(CGFloat)h;
- (void)setIntercellSpacing:(NSSize)s;
- (id)headerView;
- (NSArray *)tabViewItems;
- (id)selectedTabViewItem;
- (NSString *)label;
- (NSArray *)buttons;
- (NSString *)messageText;
- (NSString *)informativeText;
- (NSImage *)icon;
- (NSView *)accessoryView;
- (void)setImage:(NSImage *)i;
- (void)setImageScaling:(NSUInteger)s;
- (void)setWraps:(BOOL)w;
- (void)setLineBreakMode:(NSUInteger)m;
- (NSSize)size;
@end

static BOOL dbg2(void) { const char *d = getenv("MACBOX_THEME_DEBUG"); return d && atoi(d) > 1; }
static BOOL isKindOf(id o, const char *cls) { Class c = objc_getClass(cls); return c && [o isKindOfClass:c]; }
static BOOL rectEmpty(NSRect r) { return r.size.width <= 0 || r.size.height <= 0; }
static BOOL rectsIntersect(NSRect a, NSRect b) {
    return a.origin.x < b.origin.x + b.size.width && b.origin.x < a.origin.x + a.size.width &&
           a.origin.y < b.origin.y + b.size.height && b.origin.y < a.origin.y + a.size.height;
}


/* =========================================================================================
 * Fixes
 * ========================================================================================= */

/* 1. Click time from the X server. The round-1 click counter timed clicks when Cocotron queued
 *    them; with a backlog, clicks that were seconds apart on the wire arrived together and were
 *    counted as a double click. -[X11Display postXEvent:] sees the raw XEvent; its ButtonPress /
 *    ButtonRelease "time" (ms, X server clock) is used instead. XButtonEvent on LP64:
 *    int type @0 ... Time time @56. */
double g_xEventTime = -1;
/* MACBOX_R2_OFF=xtime,menu,mini,scroll switches single round-2 fixes off (diagnostics) */
static BOOL r2off(const char *name) { const char *e = getenv("MACBOX_R2_OFF"); return e && strstr(e, name); }
static void (*orig_postXEvent)(id, SEL, void *);
static void x_postXEvent(id self, SEL _cmd, void *ev) {
    int type = *(int *)ev;
    if (type == 4 || type == 5) g_xEventTime = (double)*(unsigned long *)((char *)ev + 56) / 1000.0;
    orig_postXEvent(self, _cmd, ev);
    g_xEventTime = -1;
}
static CGFloat x_scrollerWidth(id self, SEL _cmd) { return 17; }   /* ref: legacy scroller 17 pt */
static BOOL g_round2Theme, g_round2Fixes;
void macbox_hookX11Display(void) {
    static BOOL done;
    if (done) return;
    Class c = objc_getClass("X11Display");
    if (!c) return;
    done = YES;
    if (g_round2Fixes && !r2off("xtime") && class_getInstanceMethod(c, @selector(postXEvent:)))
        orig_postXEvent = (void (*)(id, SEL, void *))replace(c, @selector(postXEvent:), (IMP)x_postXEvent);
    if (g_round2Theme && class_getInstanceMethod(c, @selector(scrollerWidth)))
        replace(c, @selector(scrollerWidth), (IMP)x_scrollerWidth);
}

/* 2. Key equivalents. -[NSMenuItem initWithTitle:action:keyEquivalent:] in Cocotron sets the
 *    modifier mask to 0; on macOS it is Command (checked on the host: 0x100000). With 0, Cmd+Q
 *    never matched the "q" item, so menus' key equivalents only fired without Command. */
static id (*orig_menuItemInit)(id, SEL, NSString *, SEL, NSString *);
static id mi_init(id self, SEL _cmd, NSString *t, SEL a, NSString *k) {
    id r = orig_menuItemInit(self, _cmd, t, a, k);
    [r setKeyEquivalentModifierMask:(1 << 20)];
    return r;
}

/* 3. Minimize without a window manager. -[X11Window miniaturize] calls XIconifyWindow, which only
 *    asks a window manager; with none (macbox's setup) nothing happens. The window is ordered out
 *    and reported miniaturized instead, with the macOS notifications; -deminiaturize: brings it
 *    back. MACBOX_WM=1 keeps the X11 behaviour for setups that run a window manager. */
static char kMiniKey;
static void (*orig_miniaturize)(id, SEL, id);
static void (*orig_deminiaturize)(id, SEL, id);
static BOOL (*orig_isMiniaturized)(id, SEL);
static void w_miniaturize(NSWindow *self, SEL _cmd, id sender) {
    if (getenv("MACBOX_WM")) { orig_miniaturize(self, _cmd, sender); return; }
    if ([objc_getAssociatedObject(self, &kMiniKey) boolValue]) return;
    NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
    [nc postNotificationName:@"NSWindowWillMiniaturizeNotification" object:self];
    objc_setAssociatedObject(self, &kMiniKey, @YES, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    [self orderOut:sender];
    [nc postNotificationName:@"NSWindowDidMiniaturizeNotification" object:self];
}
static void w_deminiaturize(NSWindow *self, SEL _cmd, id sender) {
    if (![objc_getAssociatedObject(self, &kMiniKey) boolValue]) { orig_deminiaturize(self, _cmd, sender); return; }
    objc_setAssociatedObject(self, &kMiniKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    [self makeKeyAndOrderFront:sender];
    [[NSNotificationCenter defaultCenter] postNotificationName:@"NSWindowDidDeminiaturizeNotification" object:self];
}
static BOOL w_isMiniaturized(NSWindow *self, SEL _cmd) {
    return [objc_getAssociatedObject(self, &kMiniKey) boolValue] || orig_isMiniaturized(self, _cmd);
}

/* 4. Field editor scrolls to the caret. A programmatic NSTextField's cell wraps (macOS and
 *    Cocotron agree), so Cocotron gives the field editor a wrapping container as wide as the field:
 *    long text wraps onto lines below the visible one and the caret disappears. macOS scrolls a
 *    one-line field horizontally (ref: editing-*.png shows the end of the text). A one-line-high
 *    field now reports -isScrollable YES (horizontally resizable editor in a clip view) and the
 *    editor scrolls the selection into view after every size change. */
static BOOL (*orig_isScrollable)(id, SEL);
static BOOL tfc_isScrollable(id self, SEL _cmd) {
    if (orig_isScrollable(self, _cmd)) return YES;
    NSView *v = [self controlView];
    if (!isKindOf(v, "NSTextField")) return NO;
    NSFont *f = [self font] ? [self font] : [NSFont systemFontOfSize:13];
    CGFloat line = [@"Ag" sizeWithAttributes:@{NSFontAttributeName : f}].height;
    return [v frame].size.height < 2 * line;
}
static BOOL isFieldEditorTV(id tv) {
    Ivar iv = class_getInstanceVariable(objc_getClass("NSTextView"), "_isFieldEditor");
    return iv && *(BOOL *)((char *)(__bridge void *)tv + ivar_getOffset(iv));
}
static void (*orig_tvSizeToFit)(id, SEL);
static void scheduleScrollToCaret(id tv) {
    if ([objc_getAssociatedObject(tv, (void *)scheduleScrollToCaret) boolValue]) return;
    objc_setAssociatedObject(tv, (void *)scheduleScrollToCaret, @YES, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    ((void (*)(id, SEL, SEL, id, double))objc_msgSend)(tv, sel_registerName("performSelector:withObject:afterDelay:"),
                                                       sel_registerName("macbox_scrollToCaret"), nil, 0.0);
}
static void tv_sizeToFit(id self, SEL _cmd) {
    /* a horizontally resizable field editor needs an unbounded container, or the text still
     * wraps at the field width and the editor never grows */
    if (isFieldEditorTV(self) && ((BOOL (*)(id, SEL))objc_msgSend)(self, sel_registerName("isHorizontallyResizable"))) {
        id tc = ((id (*)(id, SEL))objc_msgSend)(self, sel_registerName("textContainer"));
        NSSize cs = ((NSSize (*)(id, SEL))objc_msgSend)(tc, sel_registerName("containerSize"));
        if (cs.width < 1e6) {
            ((void (*)(id, SEL, BOOL))objc_msgSend)(tc, sel_registerName("setWidthTracksTextView:"), NO);
            ((void (*)(id, SEL, NSSize))objc_msgSend)(tc, sel_registerName("setContainerSize:"), NSMakeSize(1e7, cs.height));
        }
    }
    orig_tvSizeToFit(self, _cmd);
    if (isFieldEditorTV(self)) scheduleScrollToCaret(self);
}
static void (*orig_tvSetSelectedRange)(id, SEL, NSRange);
static void tv_setSelectedRange(id self, SEL _cmd, NSRange r) {
    orig_tvSetSelectedRange(self, _cmd, r);
    /* once per run-loop turn, after layout has settled (one scroll per keystroke, not seven) */
    if (isFieldEditorTV(self)) scheduleScrollToCaret(self);
}
static void tv_scrollToCaret(id self, SEL _cmd) {
    objc_setAssociatedObject(self, (void *)scheduleScrollToCaret, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    /* size once more now that layout has settled (Cocotron's first pass leaves the editor ~60 pt
     * short of its text), via the original -sizeToFit so this does not schedule itself again */
    if (orig_tvSizeToFit) orig_tvSizeToFit(self, @selector(sizeToFit));
    [self scrollRangeToVisible:[self selectedRange]];
}

/* (An attempt to draw only the visible glyphs of a long one-line field editor - Cocotron draws
 * a whole glyph fragment per dirty rect - hung the app while typing together with the scrolling
 * above and was removed; see README "Round 2", typing cost.) */
BOOL macbox_drawFieldEditorFast(NSView *self, NSRect dirty) { return NO; }

void install_round2_fixes(void) {
    g_round2Fixes = YES;
    if (!r2off("menu")) orig_menuItemInit = (id (*)(id, SEL, NSString *, SEL, NSString *))replace(
        NSClassFromString(@"NSMenuItem"), @selector(initWithTitle:action:keyEquivalent:), (IMP)mi_init);
    Class win = NSClassFromString(@"NSWindow");
    if (!r2off("mini")) {
    orig_miniaturize = (void (*)(id, SEL, id))replace(win, @selector(miniaturize:), (IMP)w_miniaturize);
    orig_deminiaturize = (void (*)(id, SEL, id))replace(win, @selector(deminiaturize:), (IMP)w_deminiaturize);
    orig_isMiniaturized = (BOOL (*)(id, SEL))replace(win, @selector(isMiniaturized), (IMP)w_isMiniaturized);
    }
    if (!r2off("scroll")) {
    orig_isScrollable = (BOOL (*)(id, SEL))replace(NSClassFromString(@"NSTextFieldCell"), @selector(isScrollable), (IMP)tfc_isScrollable);
    orig_tvSizeToFit = (void (*)(id, SEL))replace(NSClassFromString(@"NSTextView"), @selector(sizeToFit), (IMP)tv_sizeToFit);
    orig_tvSetSelectedRange = (void (*)(id, SEL, NSRange))replace(NSClassFromString(@"NSTextView"), @selector(setSelectedRange:), (IMP)tv_setSelectedRange);
    class_addMethod(NSClassFromString(@"NSTextView"), sel_registerName("macbox_scrollToCaret"), (IMP)tv_scrollToCaret, "v@:");
    }
    macbox_hookX11Display();
}

/* =========================================================================================
 * Theme
 * ========================================================================================= */

/* ---- text field bezel outside the frame (drawn by the superview) -------------------------- */
/* The field draws nothing for its bezel when its superview is a plain NSView (whose -drawRect:
 * is v_drawRect); the superview draws the hairline 1 pt outside the frame at the top, left and
 * right, as macOS does (ref: text-light rows 97/122, columns 129/451 for a frame at 130,98). */
BOOL macbox_superviewDrawsBezel(NSView *field) {
    NSView *sv = [field superview];
    if (!sv) return NO;
    Method m = class_getInstanceMethod([sv class], @selector(drawRect:));
    return m && method_getImplementation(m) == (IMP)v_drawRect;
}
static NSRect bezelRectInSuperview(NSView *field) {
    NSRect f = [field frame];
    BOOL flipped = [[field superview] isFlipped];
    return NSMakeRect(f.origin.x - 1, flipped ? f.origin.y - 1 : f.origin.y, f.size.width + 2, f.size.height + 1);
}
void macbox_drawFieldBezels(NSView *sv) {
    Class tfc = NSClassFromString(@"NSTextField");
    for (NSView *sub in [sv subviews]) {
        if (![sub isKindOfClass:tfc] || [sub isHidden]) continue;
        id cell = [(NSControl *)sub cell];
        if (![cell isBezeled]) continue;
        NSRect r = bezelRectInSuperview(sub);
        fillRound(r, 6, C_FIELD_BORDER);
        fillRound(NSInsetRect(r, 1, 1), 5, C_WINDOW_BG);
    }
}
/* focus ring around a scroll view whose document view (a table) is first responder (ref: table) */
void macbox_drawScrollViewRings(NSView *sv) {
    Class svc = NSClassFromString(@"NSScrollView");
    for (NSView *sub in [sv subviews]) {
        if (![sub isKindOfClass:svc] || [sub isHidden]) continue;
        id doc = [sub documentView];
        if (!isKindOf(doc, "NSTableView") || [[sub window] firstResponder] != doc) continue;
        strokeRound(NSInsetRect([sub frame], -1.5, -1.5), 5, 3.5, rgba(0x007aff, isDark() ? 0.55 : 0.5));
    }
}

/* ---- scrollers (legacy style, ref: scroll-*.png, table-*.png) ---------------------------- */
static id (*orig_scrollerInit)(id, SEL, NSRect);
static id sc_init(id self, SEL _cmd, NSRect f) {
    self = orig_scrollerInit(self, _cmd, f);
    [self setArrowsPosition:2];                 /* NSScrollerArrowsNone: macOS has no arrows */
    return self;
}
static id (*orig_scrollerInitCoder)(id, SEL, id);
static id sc_initCoder(id self, SEL _cmd, id coder) {
    self = orig_scrollerInitCoder(self, _cmd, coder);
    [self setArrowsPosition:2];
    return self;
}
static CGFloat sc_width(id self, SEL _cmd) { return 17; }
static CGFloat sc_widthFor(id self, SEL _cmd, NSUInteger size) { return size == 0 ? 17 : size == 1 ? 14 : 11; }
static void sc_drawRect(NSView *self, SEL _cmd, NSRect dirty) {
    NSRect b = [self bounds];
    BOOL vertical = b.size.height > b.size.width;
    [LD(0xffffff, 0x303030) setFill];
    NSRectFill(b);
    /* slot: 10 pt wide, lighter, the knob's travel; knob: 8 pt wide, 3 pt from the ends */
    NSRect slot = vertical ? NSMakeRect(NSMidX(b) - 5, b.origin.y + 3, 10, b.size.height - 6)
                           : NSMakeRect(b.origin.x + 3, NSMidY(b) - 5, b.size.width - 6, 10);
    fillRound(slot, 5, LD(0xfafafa, 0x3b3b3b));
    /* knob from the scroller's value and proportion (Cocotron's -rectForPart: returns an empty
     * knob rect once the arrows are removed) */
    BOOL enabled = ((BOOL (*)(id, SEL))objc_msgSend)(self, sel_registerName("isEnabled"));
    CGFloat prop = ((CGFloat (*)(id, SEL))objc_msgSend)(self, sel_registerName("knobProportion"));
    CGFloat value = ((float (*)(id, SEL))objc_msgSend)(self, sel_registerName("floatValue"));
    if (enabled && prop > 0 && prop < 1) {
        CGFloat L = (vertical ? b.size.height : b.size.width) - 6;
        CGFloat kl = MAX(20, round(L * prop));
        CGFloat pos = round((L - kl) * value);
        NSRect knob;
        if (vertical) {
            CGFloat top = [self isFlipped] ? b.origin.y + 3 + pos : NSMaxY(b) - 3 - pos - kl;
            knob = NSMakeRect(NSMidX(b) - 4, top, 8, kl);
        } else knob = NSMakeRect(b.origin.x + 3 + pos, NSMidY(b) - 4, kl, 8);
        fillRound(knob, 4, LD(0x7c7c7c, 0x9d9d9d));
    }
}
/* debug + repair: Cocotron loses the table header clip view when the table overflows (see README) */
static void (*orig_svTile)(id, SEL);
static void sv_tile(NSView *self, SEL _cmd) {
    orig_svTile(self, _cmd);
    if (dbg2()) {
        Ivar iv = class_getInstanceVariable(objc_getClass("NSScrollView"), "_headerClipView");
        id hc = iv ? object_getIvar(self, iv) : nil;
        fprintf(stderr, "macbox-theme: sv tile doc=%s header=%p headerClip=%p inSuper=%d subviews=%lu\n", class_getName([[self documentView] class]),
                (__bridge void *)([[self documentView] respondsToSelector:@selector(headerView)] ? [[self documentView] headerView] : nil),
                (__bridge void *)hc, hc ? [hc superview] == self : -1, (unsigned long)[[self subviews] count]);
    }
}
/* Cocotron's -[NSScrollView setDocumentView:] does not re-tile, so the header and corner views of
 * a table set as document view are only created by a later -tile (a resize); a table that
 * overflows its scroll view (or changes row height) is then shown without its header. Re-tile
 * after setting the document view, as macOS lays out immediately. */
static void (*orig_svSetDoc)(id, SEL, id);
static void sv_setDocumentView(NSView *self, SEL _cmd, id doc) {
    orig_svSetDoc(self, _cmd, doc);
    if (isKindOf(doc, "NSTextView") && !isFieldEditorTV(doc)) ((void (*)(id, SEL))objc_msgSend)(doc, @selector(sizeToFit));
    ((void (*)(id, SEL))objc_msgSend)(self, @selector(tile));
}
/* scroll view: 1 pt hairline for line and bezel borders (ref: e5 light, 35 dark) */
static void (*orig_scrollViewDrawRect)(id, SEL, NSRect);
static void sv_drawRect(NSView *self, SEL _cmd, NSRect dirty) {
    if ([self drawsBackground] && [self backgroundColor]) {
        [[self backgroundColor] setFill];
        NSRectFill(dirty);
    }
    if ([self borderType] != 0) frameRectOver([self bounds], TL(0.102, 0.074));
}

/* NSTextView -initWithFrame: on macOS is vertically resizable with an unbounded max size, so
 * text longer than the scroll view grows the document and scrolls; Cocotron's is not. */
static id (*orig_textViewInit)(id, SEL, NSRect);
static id tvw_init(id self, SEL _cmd, NSRect f) {
    self = orig_textViewInit(self, _cmd, f);
    ((void (*)(id, SEL, BOOL))objc_msgSend)(self, sel_registerName("setVerticallyResizable:"), YES);
    ((void (*)(id, SEL, NSSize))objc_msgSend)(self, sel_registerName("setMaxSize:"), NSMakeSize(1e7, 1e7));
    /* macOS's default line fragment padding is 5 pt (ref: text starts 5 pt in) */
    id tc = ((id (*)(id, SEL))objc_msgSend)(self, sel_registerName("textContainer"));
    if ([tc respondsToSelector:sel_registerName("setLineFragmentPadding:")])
        ((void (*)(id, SEL, CGFloat))objc_msgSend)(tc, sel_registerName("setLineFragmentPadding:"), 2.5);  /* Cocotron applies it twice */
    /* and its container is unbounded in height, so the text lays out fully and the view grows */
    if ([tc respondsToSelector:sel_registerName("setHeightTracksTextView:")])
        ((void (*)(id, SEL, BOOL))objc_msgSend)(tc, sel_registerName("setHeightTracksTextView:"), NO);
    NSSize cs = ((NSSize (*)(id, SEL))objc_msgSend)(tc, sel_registerName("containerSize"));
    ((void (*)(id, SEL, NSSize))objc_msgSend)(tc, sel_registerName("setContainerSize:"), NSMakeSize(cs.width, 1e7));
    return self;
}
static void (*orig_textViewSetString)(id, SEL, NSString *);
static void tvw_setString(NSView *self, SEL _cmd, NSString *str) {
    orig_textViewSetString(self, _cmd, str);
    if (!isFieldEditorTV(self) && [[self superview] isKindOfClass:NSClassFromString(@"NSClipView")])
        ((void (*)(id, SEL))objc_msgSend)(self, @selector(sizeToFit));
}

/* ---- tables (ref: table-*.png) -------------------------------------------------------------
 * row pitch 24, intercell (17, 0), header 28 with an 11 pt title 9 pt in, column separators and
 * a bottom hairline; alternating rows white/#f4f5f5 (dark #1e1e1e/#292929); selection accent
 * #0064e1 (dark #0059d1) across the whole row with white text, grey when the table is not
 * first responder. */
/* macOS row metrics, applied the first time the table loads its data (setting them in
 * -initWithFrame: - via the setters or the ivars - left Cocotron's header view undrawn) */
static char kTableMetricsKey;
static void tableMetrics(NSView *t) {
    if ([objc_getAssociatedObject(t, &kTableMetricsKey) boolValue]) return;
    objc_setAssociatedObject(t, &kTableMetricsKey, @YES, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    [t setIntercellSpacing:NSMakeSize(17, 0)];
    [t setRowHeight:24];
    NSView *h = [t headerView];
    if (h) [h setFrameSize:NSMakeSize([h frame].size.width, 28)];
    id sv = ((id (*)(id, SEL))objc_msgSend)(t, sel_registerName("enclosingScrollView"));
    if (sv) ((void (*)(id, SEL))objc_msgSend)(sv, @selector(tile));
    if (dbg2()) fprintf(stderr, "macbox-theme: table metrics header=%p %.0fx%.0f\n", (__bridge void *)h, [h frame].size.width, [h frame].size.height);
}
static void (*orig_tableReload)(id, SEL);
static void tb_reloadData(NSView *self, SEL _cmd) {
    tableMetrics(self);
    orig_tableReload(self, _cmd);
}
static BOOL tb_acceptsFR(id self, SEL _cmd) { return YES; }
/* selection colour and the scroll view's focus ring depend on first-responder status: redraw */
static BOOL (*orig_tbBecome)(id, SEL);
static BOOL (*orig_tbResign)(id, SEL);
static void tableFocusChanged(NSView *t) {
    [t setNeedsDisplay:YES];
    id sv = ((id (*)(id, SEL))objc_msgSend)(t, sel_registerName("enclosingScrollView"));
    if (sv && [sv superview]) [[sv superview] setNeedsDisplayInRect:NSInsetRect([sv frame], -5, -5)];
}
static BOOL tb_become(NSView *self, SEL _cmd) { BOOL r = orig_tbBecome(self, _cmd); tableFocusChanged(self); return r; }
static BOOL tb_resign(NSView *self, SEL _cmd) { BOOL r = orig_tbResign(self, _cmd); tableFocusChanged(self); return r; }
/* Cocotron's -columnsInRect: counts the first visible column twice, so with macOS's 17 pt
 * intercell spacing the last column is never drawn. Columns whose span meets the rect. */
static NSRange tb_columnsInRect(NSView *self, SEL _cmd, NSRect rect) {
    NSArray *cols = ((id (*)(id, SEL))objc_msgSend)(self, sel_registerName("tableColumns"));
    NSSize sp = ((NSSize (*)(id, SEL))objc_msgSend)(self, sel_registerName("intercellSpacing"));
    CGFloat x = 0;
    NSInteger first = -1, last = -1;
    for (NSInteger i = 0; i < (NSInteger)[cols count]; i++) {
        CGFloat w = ((CGFloat (*)(id, SEL))objc_msgSend)(cols[i], sel_registerName("width")) + sp.width;
        if (x + w > rect.origin.x && x < rect.origin.x + rect.size.width) { if (first < 0) first = i; last = i; }
        x += w;
    }
    return first < 0 ? NSMakeRange(0, 0) : NSMakeRange(first, last - first + 1);
}
static id c_alternatingRows(id self, SEL _cmd) {
    return isDark() ? @[ rgb(0x1e1e1e), rgb(0x292929) ] : @[ rgb(0xffffff), rgb(0xf4f5f5) ];
}
static BOOL tableIsFocused(NSView *t) { return [[t window] firstResponder] == (NSResponder *)t; }
static void tb_highlight(NSView *self, SEL _cmd, NSRect clip) {
    if (dbg2()) fprintf(stderr, "macbox-theme: table highlight focused=%d fr=%s\n", tableIsFocused(self), class_getName([[[self window] firstResponder] class]));
    NSInteger n = [self numberOfRows];
    NSColor *c = tableIsFocused(self) ? LD(0x0064e1, 0x0059d1) : LD(0xdcdcdc, 0x464646);
    for (NSInteger r = 0; r < n; r++) {
        if (![self isRowSelected:r]) continue;
        NSRect rr = [self rectOfRow:r];
        if (!rectsIntersect(rr, clip)) continue;
        [c setFill];
        NSRectFill(rr);
    }
}
static id (*orig_preparedCell)(id, SEL, NSInteger, NSInteger);
static id tb_preparedCell(NSView *self, SEL _cmd, NSInteger col, NSInteger row) {
    id cell = orig_preparedCell(self, _cmd, col, row);
    if ([cell respondsToSelector:@selector(setTextColor:)]) {
        if ([self isRowSelected:row] && tableIsFocused(self)) [cell setTextColor:rgb(0xffffff)];
        else [cell setTextColor:C_TEXT];
    }
    return cell;
}
/* table data cells: text vertically centred in the 24 pt row, 2 pt further left (ref x = col + 8) */
NSRect macbox_tableCellFrame(NSView *view, id cell, NSRect frame) {
    if (!isKindOf(view, "NSTableView")) return frame;
    NSFont *f = [cell font] ? [cell font] : [NSFont systemFontOfSize:13];
    CGFloat line = ceil([@"Ag" sizeWithAttributes:@{NSFontAttributeName : f}].height);
    if (frame.size.height > line) {
        CGFloat d = floor((frame.size.height - line) / 2);
        frame.origin.y += [view isFlipped] ? d : -d;
        frame.size.height = line;
    }
    frame.origin.x -= 8;
    frame.size.width += 8;
    return frame;
}
static void hc_draw(id self, SEL _cmd, NSRect f, NSView *view) {
    if (dbg2()) fprintf(stderr, "macbox-theme: header cell '%s' frame %.0f,%.0f %.0fx%.0f flipped=%d view=%s\n", [[self stringValue] UTF8String],
                        f.origin.x, f.origin.y, f.size.width, f.size.height, [view isFlipped], class_getName([view class]));
    [C_WINDOW_BG setFill];
    NSRectFill(f);
    BOOL flipped = [view isFlipped];
    NSRect bottom = NSMakeRect(f.origin.x, flipped ? NSMaxY(f) - 1 : f.origin.y, f.size.width, 1);
    fillRectOver(bottom, TL(0.102, 0.15));
    /* separator at the right edge, except after the last column */
    if (NSMaxX(f) < NSMaxX([view bounds]) - 20)
        fillRectOver(NSMakeRect(NSMaxX(f) - 3, f.origin.y + 6, 1, f.size.height - 12), TL(0.102, 0.15));
    NSString *t = [self stringValue];
    NSRect tr = NSMakeRect(f.origin.x + 9, f.origin.y, f.size.width - 12, f.size.height - 1);
    drawText(t, [NSFont systemFontOfSize:11], LD(0x272727, 0xf5f5f5), tr, 0, flipped, 0);
}
static void (*orig_headerViewDraw)(id, SEL, NSRect);
static void hv_draw(NSView *self, SEL _cmd, NSRect dirty) {
    NSRect b = [self bounds];
    if (dbg2()) fprintf(stderr, "macbox-theme: header view %.0fx%.0f dirty %.0f,%.0f %.0fx%.0f superview %s %.0fx%.0f\n", b.size.width, b.size.height,
                        dirty.origin.x, dirty.origin.y, dirty.size.width, dirty.size.height, class_getName([[self superview] class]), [[self superview] frame].size.width, [[self superview] frame].size.height);
    [C_WINDOW_BG setFill];
    NSRectFill(b);
    fillRectOver(NSMakeRect(b.origin.x, [self isFlipped] ? NSMaxY(b) - 1 : b.origin.y, b.size.width, 1), TL(0.102, 0.15));
    orig_headerViewDraw(self, _cmd, dirty);
}
static void cv_draw(NSView *self, SEL _cmd, NSRect dirty) {
    NSRect b = [self bounds];
    [C_WINDOW_BG setFill];
    NSRectFill(b);
    fillRectOver(NSMakeRect(b.origin.x, [self isFlipped] ? NSMaxY(b) - 1 : b.origin.y, b.size.width, 1), TL(0.102, 0.15));
}

/* ---- tab views (ref: tabs-*.png) ----------------------------------------------------------
 * macOS 26 draws a rounded pane 7 pt inside the tab view, its top 17 pt down, and a 24 pt
 * segmented control centred on the pane's top edge (5 pt from the top); content sits 10 pt in,
 * 33 pt from the top and 13 pt from the bottom. Segment width = label + 22. */
static NSRect fromTop(NSView *v, CGFloat x, CGFloat top, CGFloat w, CGFloat h) {
    NSRect b = [v bounds];
    return NSMakeRect(b.origin.x + x, [v isFlipped] ? b.origin.y + top : NSMaxY(b) - top - h, w, h);
}
static NSFont *tabFont(void) { return [NSFont systemFontOfSize:13]; }
static CGFloat segWidth(id item) { return ceil(textSize([item label] ? [item label] : @"", tabFont()).width) + 22; }
static NSRect tabv_border(NSView *self, SEL _cmd) {
    NSRect b = [self bounds];
    return fromTop(self, 7, 17, b.size.width - 14, b.size.height - 17 - 7);
}
static NSRect tabv_content(NSView *self, SEL _cmd) {
    NSRect b = [self bounds];
    return fromTop(self, 10, 33, b.size.width - 20, b.size.height - 33 - 13);
}
static NSRect tabv_labelRect(NSView *self, SEL _cmd, NSUInteger index) {
    NSArray *items = [self tabViewItems];
    CGFloat total = 0;
    for (id it in items) total += segWidth(it);
    CGFloat x = floor(([self bounds].size.width - total) / 2);
    for (NSUInteger i = 0; i < index && i < [items count]; i++) x += segWidth(items[i]);
    return fromTop(self, x, 5, index < [items count] ? segWidth(items[index]) : 0, 24);
}
static NSRect tabv_borderAt(NSView *self, SEL _cmd, unsigned index) { return tabv_labelRect(self, _cmd, index); }
static void tabv_drawRect(NSView *self, SEL _cmd, NSRect dirty) {
    NSRect pane = tabv_border(self, _cmd);
    fillRound(pane, 8, LD(0xf1f1f1, 0x3a3a3a));
    fillRound(NSInsetRect(pane, 1, 1), 7, LD(0xf7f7f7, 0x252525));
    NSArray *items = [self tabViewItems];
    if (![items count]) return;
    NSRect first = tabv_labelRect(self, _cmd, 0), last = tabv_labelRect(self, _cmd, [items count] - 1);
    NSRect bar = NSUnionRect(first, last);
    fillRound(bar, 12, LD(0xe3e3e3, 0x3a3a3a));
    id sel = [self selectedTabViewItem];
    BOOL flipped = [self isFlipped];
    for (NSUInteger i = 0; i < [items count]; i++) {
        NSRect r = tabv_labelRect(self, _cmd, i);
        BOOL on = items[i] == sel;
        if (on) fillRound(r, 12, C_ACCENT_TOGGLE);
        drawText([items[i] label], tabFont(), on ? rgb(0xffffff) : C_CONTROL_TEXT, r, 1, flipped, 0);
    }
}

/* ---- alerts (ref: alert-light.png; the dark reference renders blank offscreen) --------------
 * macOS 26: 260 pt wide, no title bar; 64 pt icon at (20,20); bold 13 pt message at y 100 and
 * 13 pt informative text below (220 pt wide, 16 pt lines); buttons 28 pt high in one row at the
 * bottom (first button rightmost) with 16 pt margins, or stacked when there are more than two. */
static char kNoTitleBarKey;
static BOOL (*orig_hasMainMenu)(id, SEL);
static BOOL w_hasMainMenu(id self, SEL _cmd) {
    if ([objc_getAssociatedObject(self, &kNoTitleBarKey) boolValue]) return NO;
    return orig_hasMainMenu(self, _cmd);
}
static NSTextField *alertLabel(NSString *s, NSFont *f, CGFloat x, CGFloat top, CGFloat w, CGFloat contentH, CGFloat *heightOut) {
    CGFloat lineW = ceil(textSize(s ? s : @"", f).width);
    CGFloat lines = MAX(1, ceil(lineW / (w - 4)));
    /* word wrapping needs a little more than the raw width ratio */
    if (lines > 1 && fmod(lineW, w - 4) > (w - 4) * 0.7) lines += 1;
    CGFloat h = lines * 16;
    NSTextField *t = [[NSTextField alloc] initWithFrame:NSMakeRect(x, contentH - top - h, w, h)];
    t.stringValue = s ? s : @"";
    t.editable = NO; t.selectable = NO; t.bezeled = NO; t.bordered = NO; t.drawsBackground = NO;
    t.font = f;
    *heightOut = h;
    return t;
}
static void al_layout(id self, SEL _cmd) {
    NSWindow *w = [self window];
    objc_setAssociatedObject(w, &kNoTitleBarKey, @YES, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    NSView *frameView = [[w contentView] superview];
    for (NSView *v in [frameView subviews])
        if (isKindOf(v, "NSMainMenuView")) [v setHidden:YES];
    NSArray *buttons = [self buttons];
    const CGFloat W = 260, M = 20, TW = 220;
    NSFont *bold = [NSFont boldSystemFontOfSize:13], *reg = [NSFont systemFontOfSize:13];
    /* measure first (labels are positioned from the top, so the height must be known) */
    CGFloat hm = 0, hi = 0, tmp;
    NSString *info = [self informativeText];
    (void)alertLabel([self messageText], bold, M, 0, TW, 0, &hm);
    if ([info length]) (void)alertLabel(info, reg, M, 0, TW, 0, &hi);
    CGFloat top = 100 + hm + ([info length] ? 10 + hi : 0) + 16;
    NSUInteger n = [buttons count];
    BOOL stacked = n > 2;
    CGFloat buttonsH = stacked ? n * 28 + (n - 1) * 8 : 28;
    CGFloat H = top + buttonsH + 16;
    NSView *cv = [w contentView];
    for (NSView *v in [[cv subviews] copy]) [v removeFromSuperview];
    NSImage *icon = [self icon];
    if (icon) {
        Class iv = NSClassFromString(@"NSImageView");
        NSView *img = [[iv alloc] initWithFrame:NSMakeRect(M, H - 20 - 64, 64, 64)];
        [img setImage:icon];
        if ([img respondsToSelector:@selector(setImageScaling:)]) [img setImageScaling:3 /* proportionally up or down */];
        [cv addSubview:img];
    }
    [cv addSubview:alertLabel([self messageText], bold, M, 100, TW, H, &tmp)];
    if ([info length]) [cv addSubview:alertLabel(info, reg, M, 100 + hm + 10, TW, H, &tmp)];
    for (NSUInteger i = 0; i < n; i++) {
        NSButton *b = buttons[i];
        NSRect r;
        if (stacked) r = NSMakeRect(16, 16 + (n - 1 - i) * 36, W - 32, 28);
        else {
            CGFloat bw = n == 1 ? W - 32 : (W - 32 - 8) / 2;
            r = NSMakeRect(n == 1 ? 16 : (i == 0 ? 16 + bw + 8 : 16), 16, bw, 28);
        }
        [b setFrame:r];
        [b setBezelStyle:NSBezelStyleRounded];
        if (i == 0) [b setKeyEquivalent:@"\r"];
        [cv addSubview:b];
    }
    NSRect sf = [[NSScreen mainScreen] frame];
    NSRect fr = [w frameRectForContentRect:NSMakeRect(0, 0, W, H)];
    fr.origin = NSMakePoint(floor(NSMidX(sf) - fr.size.width / 2), floor(NSMidY(sf) - fr.size.height / 2 + 100));
    [w setFrame:fr display:NO];
}

/* ---- menus (no reference: macOS menus are not in an app's window list, so they cannot be
 *      rendered offscreen; values follow macOS 26 menus as drawn in the HIG) ---------------- */
static void gs_menuWindowBg(id self, SEL _cmd, NSRect r) {
    fillRound(r, 0, LD(0xf6f6f6, 0x2b2b2b));
    frameRectOver(r, TL(0.12, 0.2));
}
static void gs_menuSelection(id self, SEL _cmd, NSRect r, BOOL enabled) {
    fillRound(NSInsetRect(r, 5, 0), 5, C_ACCENT);
}
static void gs_menuSeparator(id self, SEL _cmd, NSRect r) {
    fillRectOver(NSMakeRect(r.origin.x + 10, floor(NSMidY(r)), r.size.width - 20, 1), TL(0.1, 0.15));
}
static void gs_menuText(id self, SEL _cmd, NSString *s, NSRect r, BOOL enabled, BOOL selected) {
    NSColor *c = selected ? rgb(0xffffff) : enabled ? C_LABEL : C_DISABLED_TEXT;
    NSDictionary *a = @{NSFontAttributeName : [NSFont systemFontOfSize:13], NSForegroundColorAttributeName : c};
    [s drawAtPoint:NSMakePoint(r.origin.x, r.origin.y) withAttributes:a];
}

/* ---- window corners: an X SHAPE bounding region with 16 pt rounded corners -----------------
 * (macOS 26 titled windows without a toolbar; an estimate - the offscreen reference does not
 * include corners). There is no compositor under Xvfb, so no shadow and no antialiased edge.
 * MACBOX_THEME_CORNERS=off disables it. */
typedef struct { short x, y; unsigned short width, height; } MBXRect;
static void (*pXShapeCombineRectangles)(void *, unsigned long, int, int, int, MBXRect *, int, int, int);
extern void *dlopen(const char *path, int mode);
extern void *dlsym(void *handle, const char *symbol);
void macbox_applyCorners(NSWindow *w) {
    const char *off = getenv("MACBOX_THEME_CORNERS");
    if (off && (!strcmp(off, "off") || !strcmp(off, "0"))) return;
    if (!([w styleMask] & NSWindowStyleMaskTitled)) return;
    if (!pXShapeCombineRectangles) {
        static BOOL tried;
        if (tried) return;
        tried = YES;
        void *h = dlopen("/usr/lib/native/libXext.dylib", 1);
        if (h) pXShapeCombineRectangles = (void (*)(void *, unsigned long, int, int, int, MBXRect *, int, int, int))dlsym(h, "XShapeCombineRectangles");
        if (!pXShapeCombineRectangles) return;
    }
    id pw = [w platformWindow];
    if (!pw) return;
    Ivar dv = class_getInstanceVariable([pw class], "_display"), wv = class_getInstanceVariable([pw class], "_window");
    if (!dv || !wv) return;
    void *display = *(void **)((char *)(__bridge void *)pw + ivar_getOffset(dv));
    unsigned long xwin = *(unsigned long *)((char *)(__bridge void *)pw + ivar_getOffset(wv));
    if (!display || !xwin) return;
    const int R = 16;
    int W = (int)[w frame].size.width, H = (int)[w frame].size.height;
    MBXRect rects[2 * R + 1];
    int n = 0;
    for (int y = 0; y < R; y++) {
        double dy = R - y - 0.5;
        int dx = (int)ceil(R - sqrt((double)R * R - dy * dy));
        rects[n++] = (MBXRect){(short)dx, (short)y, (unsigned short)(W - 2 * dx), 1};
        rects[n++] = (MBXRect){(short)dx, (short)(H - 1 - y), (unsigned short)(W - 2 * dx), 1};
    }
    rects[n++] = (MBXRect){0, (short)R, (unsigned short)W, (unsigned short)(H - 2 * R)};
    pXShapeCombineRectangles(display, xwin, 0 /* ShapeBounding */, 0, 0, rects, n, 0 /* ShapeSet */, 0);
}
static void (*orig_setFrameDisplay)(id, SEL, NSRect, BOOL);
static void w_setFrameDisplay(NSWindow *self, SEL _cmd, NSRect f, BOOL d) {
    NSSize old = [self frame].size;
    orig_setFrameDisplay(self, _cmd, f, d);
    if ((old.width != f.size.width || old.height != f.size.height) && [self isVisible]) macbox_applyCorners(self);
}
static void (*orig_orderFrontR2)(id, SEL, id);
static void w_orderFrontR2(NSWindow *self, SEL _cmd, id sender) {
    orig_orderFrontR2(self, _cmd, sender);
    macbox_applyCorners(self);
}

void install_round2_theme(void) {
    g_round2Theme = YES;
    Class sc = NSClassFromString(@"NSScroller");
    {
    orig_scrollerInit = (id (*)(id, SEL, NSRect))replace(sc, @selector(initWithFrame:), (IMP)sc_init);
    orig_scrollerInitCoder = (id (*)(id, SEL, id))replace(sc, @selector(initWithCoder:), (IMP)sc_initCoder);
    replaceClass(sc, @selector(scrollerWidth), (IMP)sc_width);
    if (class_getClassMethod(sc, @selector(scrollerWidthForControlSize:)))
        replaceClass(sc, @selector(scrollerWidthForControlSize:), (IMP)sc_widthFor);
    replace(sc, @selector(drawRect:), (IMP)sc_drawRect);
    }
    orig_svTile = (void (*)(id, SEL))replace(NSClassFromString(@"NSScrollView"), @selector(tile), (IMP)sv_tile);
    orig_svSetDoc = (void (*)(id, SEL, id))replace(NSClassFromString(@"NSScrollView"), @selector(setDocumentView:), (IMP)sv_setDocumentView);
    orig_textViewInit = (id (*)(id, SEL, NSRect))replace(NSClassFromString(@"NSTextView"), @selector(initWithFrame:), (IMP)tvw_init);
    orig_textViewSetString = (void (*)(id, SEL, NSString *))replace(NSClassFromString(@"NSTextView"), @selector(setString:), (IMP)tvw_setString);
    orig_scrollViewDrawRect = (void (*)(id, SEL, NSRect))replace(NSClassFromString(@"NSScrollView"), @selector(drawRect:), (IMP)sv_drawRect);

    Class tb = NSClassFromString(@"NSTableView");
    {
    orig_tableReload = (void (*)(id, SEL))replace(tb, @selector(reloadData), (IMP)tb_reloadData);
    replace(tb, @selector(highlightSelectionInClipRect:), (IMP)tb_highlight);
    replace(tb, @selector(columnsInRect:), (IMP)tb_columnsInRect);
    orig_tbBecome = (BOOL (*)(id, SEL))replace(tb, @selector(becomeFirstResponder), (IMP)tb_become);
    orig_tbResign = (BOOL (*)(id, SEL))replace(tb, @selector(resignFirstResponder), (IMP)tb_resign);
    class_replaceMethod(tb, @selector(acceptsFirstResponder), (IMP)tb_acceptsFR, "c@:");
    orig_preparedCell = (id (*)(id, SEL, NSInteger, NSInteger))replace(tb, @selector(preparedCellAtColumn:row:), (IMP)tb_preparedCell);
    replaceClass(NSClassFromString(@"NSColor"), @selector(controlAlternatingRowBackgroundColors), (IMP)c_alternatingRows);
    }
    {
    replace(NSClassFromString(@"NSTableHeaderCell"), @selector(drawWithFrame:inView:), (IMP)hc_draw);
    orig_headerViewDraw = (void (*)(id, SEL, NSRect))replace(NSClassFromString(@"NSTableHeaderView"), @selector(drawRect:), (IMP)hv_draw);
    if (NSClassFromString(@"NSTableCornerView")) replace(NSClassFromString(@"NSTableCornerView"), @selector(drawRect:), (IMP)cv_draw);
    }
    {

    Class tv = NSClassFromString(@"NSTabView");
    replace(tv, @selector(rectForBorder), (IMP)tabv_border);
    replace(tv, @selector(contentRect), (IMP)tabv_content);
    replace(tv, @selector(rectForItemLabelAtIndex:), (IMP)tabv_labelRect);
    if (class_getInstanceMethod(tv, @selector(rectForItemBorderAtIndex:)))
        replace(tv, @selector(rectForItemBorderAtIndex:), (IMP)tabv_borderAt);
    replace(tv, @selector(drawRect:), (IMP)tabv_drawRect);

    replace(NSClassFromString(@"NSAlert"), @selector(layout), (IMP)al_layout);
    orig_hasMainMenu = (BOOL (*)(id, SEL))replace(NSClassFromString(@"NSWindow"), @selector(hasMainMenu), (IMP)w_hasMainMenu);

    Class gs = NSClassFromString(@"NSGraphicsStyle");
    replace(gs, @selector(drawMenuWindowBackgroundInRect:), (IMP)gs_menuWindowBg);
    replace(gs, @selector(drawMenuSelectionInRect:enabled:), (IMP)gs_menuSelection);
    replace(gs, @selector(drawMenuSeparatorInRect:), (IMP)gs_menuSeparator);
    replace(gs, @selector(drawMenuItemText:inRect:enabled:selected:), (IMP)gs_menuText);

    }
    const char *corners = getenv("MACBOX_THEME_CORNERS");
    if (!(corners && (!strcmp(corners, "off") || !strcmp(corners, "0")))) {
        Class win = NSClassFromString(@"NSWindow");
        orig_setFrameDisplay = (void (*)(id, SEL, NSRect, BOOL))replace(win, @selector(setFrame:display:), (IMP)w_setFrameDisplay);
        orig_orderFrontR2 = (void (*)(id, SEL, id))replace(win, @selector(orderFront:), (IMP)w_orderFrontR2);
    }
    macbox_hookX11Display();
}
