/* macbox compat -- Auto Layout anchors/constraints and NSStackView for Darling.
 * SPDX-License-Identifier: MIT OR Apache-2.0
 * Written from scratch for macbox (clean room: no Apple or Darling code).
 *
 * Darling's NSLayoutConstraint, NSLayoutAnchor, NSLayoutDimension and
 * NSStackView are forwarding stubs. This file gives them behaviour through
 * categories (state in associated objects), defines the missing
 * NSLayoutXAxisAnchor / NSLayoutYAxisAnchor classes, and lays views out with a
 * small direct solver:
 *
 *   For each container view V (top-down over every window's content view), the
 *   direct subviews of V that have translatesAutoresizingMaskIntoConstraints == NO
 *   get four unknowns (x, y, width, height) in V's top-down coordinates. Every
 *   active constraint touching one of them becomes a linear equation. The solver
 *   repeatedly solves equations that have one unknown left (required ones first,
 *   then lower priorities). When it gets stuck it gives one unknown a default --
 *   sizes use the intrinsic content size, positions the current frame -- clamped
 *   by any inequality that bounds it, and continues.
 *
 * That handles pinning edges (with insets), centring, fixed / proportional /
 * equal sizes and sibling chains. It is not Cassowary: over-constrained systems
 * keep the first solution, and inequalities only clamp defaults.
 * NSStackView arranges its arranged subviews directly (no constraint objects).
 * Layout runs on the next run-loop turn after a change, on window resize, and
 * synchronously from -layoutSubtreeIfNeeded / -[NSWindow layoutIfNeeded]. */
#import <AppKit/AppKit.h>
#import <objc/runtime.h>
#import <math.h>
#ifndef MAX
#define MAX(a, b) ((a) > (b) ? (a) : (b))
#endif
#ifndef MIN
#define MIN(a, b) ((a) < (b) ? (a) : (b))
#endif

/* ================================================================ state */
@interface MBXConstraintState : NSObject {
@public
    id first, second;                 /* strong; released on deactivation */
    NSLayoutAttribute attr1, attr2;
    NSLayoutRelation relation;
    CGFloat multiplier, constant;
    NSLayoutPriority priority;
    BOOL active;
    NSString *identifier;
    __unsafe_unretained NSView *owner;
}
@end
@implementation MBXConstraintState
@end

@interface MBXAnchorState : NSObject {
@public
    __unsafe_unretained NSView *item;  /* the view owns no reference to its anchors */
    NSLayoutAttribute attr;
}
@end
@implementation MBXAnchorState
@end

static const void *kMBXConstraint = &kMBXConstraint;
static const void *kMBXAnchor = &kMBXAnchor;
static const void *kMBXNeedsUpdate = &kMBXNeedsUpdate;
static NSMutableArray<NSLayoutConstraint *> *gActive;
static BOOL gScheduled, gInPass;

static MBXConstraintState *CS(NSLayoutConstraint *c) { return objc_getAssociatedObject(c, kMBXConstraint); }
static MBXAnchorState *AS(NSLayoutAnchor *a) { return objc_getAssociatedObject(a, kMBXAnchor); }

static void mbx_scheduleLayout(void);
static void mbx_layoutTree(NSView *v);

/* Nearest view that is an ancestor of (or equal to) both. Darling's
 * -ancestorSharedWithView: only logs "unimplemented"; compat replaces it with this. */
static NSView *mbx_commonAncestor(NSView *a, NSView *b) {
    for (NSView *x = a; x; x = x.superview)
        for (NSView *y = b; y; y = y.superview)
            if (x == y) return x;
    return nil;
}
static void mbx_arrangeStack(NSStackView *s);

/* ================================================================ NSLayoutConstraint */
@implementation NSLayoutConstraint (MacboxCompatLayout)
+ (instancetype)constraintWithItem:(id)view1 attribute:(NSLayoutAttribute)attr1 relatedBy:(NSLayoutRelation)relation
                            toItem:(id)view2 attribute:(NSLayoutAttribute)attr2 multiplier:(CGFloat)multiplier constant:(CGFloat)c {
    NSLayoutConstraint *k = [[self alloc] init];
    MBXConstraintState *s = [MBXConstraintState new];
    s->first = view1; s->second = view2;
    s->attr1 = attr1; s->attr2 = view2 ? attr2 : NSLayoutAttributeNotAnAttribute;
    s->relation = relation; s->multiplier = multiplier; s->constant = c;
    s->priority = NSLayoutPriorityRequired;
    objc_setAssociatedObject(k, kMBXConstraint, s, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    return k;
}
+ (void)activateConstraints:(NSArray<NSLayoutConstraint *> *)constraints {
    for (NSLayoutConstraint *c in constraints) c.active = YES;
}
+ (void)deactivateConstraints:(NSArray<NSLayoutConstraint *> *)constraints {
    for (NSLayoutConstraint *c in constraints) c.active = NO;
}
- (BOOL)isActive { return CS(self)->active; }
- (void)setActive:(BOOL)active {
    MBXConstraintState *s = CS(self);
    if (!s || s->active == active) return;
    if (!gActive) gActive = [NSMutableArray new];
    s->active = active;
    if (active) {
        NSView *a = s->first, *b = s->second;
        NSView *owner = a;
        if ([b isKindOfClass:[NSView class]] && [a isKindOfClass:[NSView class]]) {
            NSView *shared = mbx_commonAncestor(a, b);
            if (shared) owner = shared;
        }
        s->owner = owner;
        [gActive addObject:self];
    } else {
        s->owner = nil;
        [gActive removeObjectIdenticalTo:self];
    }
    mbx_scheduleLayout();
}
- (NSLayoutPriority)priority { return CS(self)->priority; }
- (void)setPriority:(NSLayoutPriority)p { CS(self)->priority = p; if (CS(self)->active) mbx_scheduleLayout(); }
- (CGFloat)constant { return CS(self)->constant; }
- (void)setConstant:(CGFloat)c { CS(self)->constant = c; if (CS(self)->active) mbx_scheduleLayout(); }
- (CGFloat)multiplier { return CS(self)->multiplier; }
- (id)firstItem { return CS(self)->first; }
- (id)secondItem { return CS(self)->second; }
- (NSLayoutAttribute)firstAttribute { return CS(self)->attr1; }
- (NSLayoutAttribute)secondAttribute { return CS(self)->attr2; }
- (NSLayoutRelation)relation { return CS(self)->relation; }
- (NSString *)identifier { return CS(self)->identifier; }
- (void)setIdentifier:(NSString *)identifier { CS(self)->identifier = [identifier copy]; }
@end

/* ================================================================ anchors */
@implementation NSLayoutXAxisAnchor
@end
@implementation NSLayoutYAxisAnchor
@end

static id mbx_anchor(Class cls, NSView *view, NSLayoutAttribute attr) {
    NSLayoutAnchor *a = [[cls alloc] init];
    MBXAnchorState *s = [MBXAnchorState new];
    s->item = view; s->attr = attr;
    objc_setAssociatedObject(a, kMBXAnchor, s, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    return a;
}

static NSLayoutConstraint *mbx_anchorConstraint(NSLayoutAnchor *a, NSLayoutAnchor *b, NSLayoutRelation rel, CGFloat m, CGFloat c) {
    MBXAnchorState *sa = AS(a), *sb = b ? AS(b) : nil;
    return [NSLayoutConstraint constraintWithItem:sa->item attribute:sa->attr relatedBy:rel
                                           toItem:sb ? sb->item : nil
                                        attribute:sb ? sb->attr : NSLayoutAttributeNotAnAttribute
                                       multiplier:m constant:c];
}

@implementation NSLayoutAnchor (MacboxCompatLayout)
- (NSLayoutConstraint *)constraintEqualToAnchor:(NSLayoutAnchor *)anchor {
    return mbx_anchorConstraint(self, anchor, NSLayoutRelationEqual, 1, 0);
}
- (NSLayoutConstraint *)constraintGreaterThanOrEqualToAnchor:(NSLayoutAnchor *)anchor {
    return mbx_anchorConstraint(self, anchor, NSLayoutRelationGreaterThanOrEqual, 1, 0);
}
- (NSLayoutConstraint *)constraintLessThanOrEqualToAnchor:(NSLayoutAnchor *)anchor {
    return mbx_anchorConstraint(self, anchor, NSLayoutRelationLessThanOrEqual, 1, 0);
}
- (NSLayoutConstraint *)constraintEqualToAnchor:(NSLayoutAnchor *)anchor constant:(CGFloat)c {
    return mbx_anchorConstraint(self, anchor, NSLayoutRelationEqual, 1, c);
}
- (NSLayoutConstraint *)constraintGreaterThanOrEqualToAnchor:(NSLayoutAnchor *)anchor constant:(CGFloat)c {
    return mbx_anchorConstraint(self, anchor, NSLayoutRelationGreaterThanOrEqual, 1, c);
}
- (NSLayoutConstraint *)constraintLessThanOrEqualToAnchor:(NSLayoutAnchor *)anchor constant:(CGFloat)c {
    return mbx_anchorConstraint(self, anchor, NSLayoutRelationLessThanOrEqual, 1, c);
}
@end

@implementation NSLayoutDimension (MacboxCompatLayout)
- (NSLayoutConstraint *)constraintEqualToConstant:(CGFloat)c {
    return mbx_anchorConstraint(self, nil, NSLayoutRelationEqual, 0, c);
}
- (NSLayoutConstraint *)constraintGreaterThanOrEqualToConstant:(CGFloat)c {
    return mbx_anchorConstraint(self, nil, NSLayoutRelationGreaterThanOrEqual, 0, c);
}
- (NSLayoutConstraint *)constraintLessThanOrEqualToConstant:(CGFloat)c {
    return mbx_anchorConstraint(self, nil, NSLayoutRelationLessThanOrEqual, 0, c);
}
- (NSLayoutConstraint *)constraintEqualToAnchor:(NSLayoutDimension *)anchor multiplier:(CGFloat)m {
    return mbx_anchorConstraint(self, anchor, NSLayoutRelationEqual, m, 0);
}
- (NSLayoutConstraint *)constraintEqualToAnchor:(NSLayoutDimension *)anchor multiplier:(CGFloat)m constant:(CGFloat)c {
    return mbx_anchorConstraint(self, anchor, NSLayoutRelationEqual, m, c);
}
@end

/* ================================================================ sizes */
/* An equality "view.width/height == constant" with no second item, if active. */
static BOOL mbx_explicitSize(NSView *v, NSLayoutAttribute attr, CGFloat *out) {
    for (NSLayoutConstraint *c in gActive) {
        MBXConstraintState *s = CS(c);
        if (s->first == v && s->attr1 == attr && !s->second && s->relation == NSLayoutRelationEqual &&
            s->priority >= NSLayoutPriorityRequired) {
            *out = s->constant;
            return YES;
        }
    }
    return NO;
}

/* Size a view wants: explicit size constraints, then intrinsic size, then frame. */
static NSSize mbx_preferredSize(NSView *v) {
    NSSize in = [v intrinsicContentSize];
    NSSize f = v.frame.size;
    NSSize r = NSMakeSize(in.width == NSViewNoIntrinsicMetric ? f.width : in.width,
                          in.height == NSViewNoIntrinsicMetric ? f.height : in.height);
    CGFloat e;
    if (mbx_explicitSize(v, NSLayoutAttributeWidth, &e)) r.width = e;
    if (mbx_explicitSize(v, NSLayoutAttributeHeight, &e)) r.height = e;
    return r;
}

/* ================================================================ solver */
enum { MBX_X = 0, MBX_Y = 1, MBX_W = 2, MBX_H = 3 };
typedef struct { int var[4]; double coef[4]; int n; double c; } MBXExpr;

typedef struct {
    __unsafe_unretained NSView *container;
    CGFloat W, H;
    __unsafe_unretained NSArray<NSView *> *children;
    double *val;
    BOOL *known;
} MBXLevel;

static void ex_add(MBXExpr *e, int var, double coef) {
    for (int i = 0; i < e->n; i++) if (e->var[i] == var) { e->coef[i] += coef; return; }
    e->var[e->n] = var; e->coef[e->n] = coef; e->n++;
}

/* Rect (top-down coordinates of the container) of a view that is not being solved. */
static BOOL mbx_knownRect(MBXLevel *L, NSView *v, NSRect *out) {
    if (v == L->container) { *out = NSMakeRect(0, 0, L->W, L->H); return YES; }
    if (![v isKindOfClass:[NSView class]] || !mbx_commonAncestor(v, L->container)) return NO;
    NSRect r = [L->container convertRect:v.bounds fromView:v];
    if (!L->container.isFlipped) r.origin.y = L->H - r.origin.y - r.size.height;
    *out = r;
    return YES;
}

/* Linear expression for item.attr. Returns NO if the item cannot be placed. */
static BOOL mbx_expr(MBXLevel *L, id item, NSLayoutAttribute attr, double scale, MBXExpr *e) {
    if (!item || attr == NSLayoutAttributeNotAnAttribute) return YES;
    NSUInteger idx = [L->children indexOfObjectIdenticalTo:item];
    if (idx != NSNotFound) {
        int b = (int)idx * 4;
        switch (attr) {
        case NSLayoutAttributeLeft: case NSLayoutAttributeLeading:
            ex_add(e, b + MBX_X, scale); break;
        case NSLayoutAttributeRight: case NSLayoutAttributeTrailing:
            ex_add(e, b + MBX_X, scale); ex_add(e, b + MBX_W, scale); break;
        case NSLayoutAttributeTop: case NSLayoutAttributeFirstBaseline:
            ex_add(e, b + MBX_Y, scale); break;
        case NSLayoutAttributeBottom: case NSLayoutAttributeLastBaseline:
            ex_add(e, b + MBX_Y, scale); ex_add(e, b + MBX_H, scale); break;
        case NSLayoutAttributeWidth: ex_add(e, b + MBX_W, scale); break;
        case NSLayoutAttributeHeight: ex_add(e, b + MBX_H, scale); break;
        case NSLayoutAttributeCenterX: ex_add(e, b + MBX_X, scale); ex_add(e, b + MBX_W, scale * 0.5); break;
        case NSLayoutAttributeCenterY: ex_add(e, b + MBX_Y, scale); ex_add(e, b + MBX_H, scale * 0.5); break;
        default: return NO;
        }
        return YES;
    }
    NSRect r;
    if (!mbx_knownRect(L, item, &r)) return NO;
    double v;
    switch (attr) {
    case NSLayoutAttributeLeft: case NSLayoutAttributeLeading: v = NSMinX(r); break;
    case NSLayoutAttributeRight: case NSLayoutAttributeTrailing: v = NSMaxX(r); break;
    case NSLayoutAttributeTop: case NSLayoutAttributeFirstBaseline: v = NSMinY(r); break;
    case NSLayoutAttributeBottom: case NSLayoutAttributeLastBaseline: v = NSMaxY(r); break;
    case NSLayoutAttributeWidth: v = r.size.width; break;
    case NSLayoutAttributeHeight: v = r.size.height; break;
    case NSLayoutAttributeCenterX: v = NSMidX(r); break;
    case NSLayoutAttributeCenterY: v = NSMidY(r); break;
    default: return NO;
    }
    e->c += scale * v;
    return YES;
}

/* constraint as  sum(coef*var) + c  REL 0 */
static BOOL mbx_equation(MBXLevel *L, MBXConstraintState *s, MBXExpr *e) {
    memset(e, 0, sizeof *e);
    if (!mbx_expr(L, s->first, s->attr1, 1, e)) return NO;
    if (!mbx_expr(L, s->second, s->attr2, -s->multiplier, e)) return NO;
    e->c -= s->constant;
    return YES;
}

/* With known values substituted: number of unknown vars, the last one, its coefficient, and the constant part. */
static int mbx_reduce(MBXLevel *L, const MBXExpr *e, int *uvar, double *ucoef, double *rest) {
    int n = 0;
    *rest = e->c;
    for (int i = 0; i < e->n; i++) {
        if (e->coef[i] == 0) continue;
        if (L->known[e->var[i]]) *rest += e->coef[i] * L->val[e->var[i]];
        else { n++; *uvar = e->var[i]; *ucoef = e->coef[i]; }
    }
    return n;
}

static BOOL mbx_propagate(MBXLevel *L, NSArray<NSLayoutConstraint *> *cs, BOOL required) {
    BOOL any = NO, progress = YES;
    while (progress) {
        progress = NO;
        for (NSLayoutConstraint *c in cs) {
            MBXConstraintState *s = CS(c);
            if (s->relation != NSLayoutRelationEqual) continue;
            if (required != (s->priority >= NSLayoutPriorityRequired)) continue;
            MBXExpr e;
            if (!mbx_equation(L, s, &e)) continue;
            int uv; double uc, rest;
            if (mbx_reduce(L, &e, &uv, &uc, &rest) != 1) continue;
            L->val[uv] = -rest / uc;
            L->known[uv] = YES;
            progress = any = YES;
        }
    }
    return any;
}

/* Clamp a default value for var by inequalities whose only unknown is var. */
static double mbx_clamp(MBXLevel *L, NSArray<NSLayoutConstraint *> *cs, int var, double d) {
    for (NSLayoutConstraint *c in cs) {
        MBXConstraintState *s = CS(c);
        if (s->relation == NSLayoutRelationEqual) continue;
        MBXExpr e;
        if (!mbx_equation(L, s, &e)) continue;
        int uv; double uc, rest;
        if (mbx_reduce(L, &e, &uv, &uc, &rest) != 1 || uv != var) continue;
        double bound = -rest / uc;
        /* uc*v + rest >= 0  ->  v >= bound if uc > 0, else v <= bound */
        BOOL ge = (s->relation == NSLayoutRelationGreaterThanOrEqual) == (uc > 0);
        if (ge && d < bound) d = bound;
        if (!ge && d > bound) d = bound;
    }
    return d;
}

static void mbx_solveChildren(NSView *V, NSArray<NSView *> *exclude) {
    if (!gActive.count) return;
    NSMutableArray<NSView *> *children = [NSMutableArray array];
    for (NSView *sv in V.subviews)
        if (!sv.translatesAutoresizingMaskIntoConstraints && ![exclude containsObject:sv]) [children addObject:sv];
    if (!children.count) return;
    NSMutableArray<NSLayoutConstraint *> *cs = [NSMutableArray array];
    for (NSLayoutConstraint *c in gActive) {
        MBXConstraintState *s = CS(c);
        if ([children indexOfObjectIdenticalTo:s->first] != NSNotFound ||
            (s->second && [children indexOfObjectIdenticalTo:s->second] != NSNotFound))
            [cs addObject:c];
    }
    if (!cs.count) return;
    [cs sortWithOptions:NSSortStable usingComparator:^NSComparisonResult(NSLayoutConstraint *a, NSLayoutConstraint *b) {
        float pa = CS(a)->priority, pb = CS(b)->priority;
        return pa > pb ? NSOrderedAscending : pa < pb ? NSOrderedDescending : NSOrderedSame;
    }];

    NSUInteger nv = children.count * 4;
    double val[nv];
    BOOL known[nv];
    memset(val, 0, sizeof val);
    memset(known, 0, sizeof known);
    MBXLevel L = { V, V.bounds.size.width, V.bounds.size.height, children, val, known };

    for (int guard = 0; guard < (int)nv + 2; guard++) {
        mbx_propagate(&L, cs, YES);
        mbx_propagate(&L, cs, NO);
        /* Next default: first unknown size, else first unknown position. */
        int pick = -1;
        for (int pass = 0; pass < 2 && pick < 0; pass++)
            for (NSUInteger i = 0; i < children.count && pick < 0; i++)
                for (int k = pass ? MBX_X : MBX_W; k <= (pass ? MBX_Y : MBX_H); k++)
                    if (!known[i * 4 + k]) { pick = (int)i * 4 + k; break; }
        if (pick < 0) break;
        NSView *v = children[pick / 4];
        int k = pick % 4;
        double d;
        if (k == MBX_W || k == MBX_H) {
            NSSize p = mbx_preferredSize(v);
            d = k == MBX_W ? p.width : p.height;
        } else {
            NSRect r = v.frame;
            if (!V.isFlipped) r.origin.y = L.H - r.origin.y - r.size.height;
            d = k == MBX_X ? r.origin.x : r.origin.y;
        }
        val[pick] = mbx_clamp(&L, cs, pick, d);
        known[pick] = YES;
    }

    for (NSUInteger i = 0; i < children.count; i++) {
        NSView *v = children[i];
        /* Integral frames (as AppKit's backing-aligned layout gives); "+ 0.0" turns -0 into 0. */
        double x = round(val[i * 4 + MBX_X]) + 0.0, y = round(val[i * 4 + MBX_Y]) + 0.0;
        double w = MAX(0, round(val[i * 4 + MBX_W])) + 0.0, h = MAX(0, round(val[i * 4 + MBX_H])) + 0.0;
        NSRect f = NSMakeRect(x, V.isFlipped ? y : L.H - y - h, w, h);
        if (!NSEqualRects(f, v.frame)) {
            [v setFrame:f];
            [v setNeedsDisplay:YES];
        }
    }
}

/* ================================================================ passes */
@interface MBXLayoutScheduler : NSObject
+ (void)runPass;
@end

static void mbx_updateConstraintsTree(NSView *v) {
    if ([objc_getAssociatedObject(v, kMBXNeedsUpdate) boolValue]) {
        objc_setAssociatedObject(v, kMBXNeedsUpdate, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        [v updateConstraints];
    }
    for (NSView *s in v.subviews) mbx_updateConstraintsTree(s);
}

static void mbx_layoutTree(NSView *v) {
    [v layout];
    for (NSView *s in [v.subviews copy]) mbx_layoutTree(s);
}

static void mbx_layoutRoot(NSView *root) {
    if (!root) return;
    BOOL was = gInPass;
    gInPass = YES;
    mbx_updateConstraintsTree(root);
    /* Twice: a second pass picks up intrinsic sizes that depend on the first
     * (nested stacks inside constrained containers). */
    mbx_layoutTree(root);
    mbx_layoutTree(root);
    gInPass = was;
    [root setNeedsDisplay:YES];
}

@implementation MBXLayoutScheduler
+ (void)runPass {
    gScheduled = NO;
    for (NSWindow *w in [NSApp windows]) mbx_layoutRoot(w.contentView);
}
+ (void)windowDidResize:(NSNotification *)n {
    mbx_scheduleLayout();
}
@end

static void mbx_scheduleLayout(void) {
    static BOOL observing;
    if (!observing) {
        observing = YES;
        [[NSNotificationCenter defaultCenter] addObserver:[MBXLayoutScheduler class] selector:@selector(windowDidResize:)
                                                     name:NSWindowDidResizeNotification object:nil];
    }
    if (gScheduled || gInPass) return;
    gScheduled = YES;
    [[MBXLayoutScheduler class] performSelector:@selector(runPass) withObject:nil afterDelay:0];
}

static NSView *mbx_topAncestor(NSView *v) {
    if (v.window.contentView) return v.window.contentView;
    while (v.superview) v = v.superview;
    return v;
}

/* ================================================================ NSView */
@implementation NSView (MacboxCompatLayout)
- (NSLayoutXAxisAnchor *)leadingAnchor { return mbx_anchor([NSLayoutXAxisAnchor class], self, NSLayoutAttributeLeading); }
- (NSLayoutXAxisAnchor *)trailingAnchor { return mbx_anchor([NSLayoutXAxisAnchor class], self, NSLayoutAttributeTrailing); }
- (NSLayoutXAxisAnchor *)leftAnchor { return mbx_anchor([NSLayoutXAxisAnchor class], self, NSLayoutAttributeLeft); }
- (NSLayoutXAxisAnchor *)rightAnchor { return mbx_anchor([NSLayoutXAxisAnchor class], self, NSLayoutAttributeRight); }
- (NSLayoutXAxisAnchor *)centerXAnchor { return mbx_anchor([NSLayoutXAxisAnchor class], self, NSLayoutAttributeCenterX); }
- (NSLayoutYAxisAnchor *)topAnchor { return mbx_anchor([NSLayoutYAxisAnchor class], self, NSLayoutAttributeTop); }
- (NSLayoutYAxisAnchor *)bottomAnchor { return mbx_anchor([NSLayoutYAxisAnchor class], self, NSLayoutAttributeBottom); }
- (NSLayoutYAxisAnchor *)centerYAnchor { return mbx_anchor([NSLayoutYAxisAnchor class], self, NSLayoutAttributeCenterY); }
- (NSLayoutDimension *)widthAnchor { return mbx_anchor([NSLayoutDimension class], self, NSLayoutAttributeWidth); }
- (NSLayoutDimension *)heightAnchor { return mbx_anchor([NSLayoutDimension class], self, NSLayoutAttributeHeight); }

- (NSArray<NSLayoutConstraint *> *)constraints {
    NSMutableArray *r = [NSMutableArray array];
    for (NSLayoutConstraint *c in gActive) if (CS(c)->owner == self) [r addObject:c];
    return r;
}
- (void)addConstraint:(NSLayoutConstraint *)c {
    c.active = YES;
    CS(c)->owner = self;
}
- (void)addConstraints:(NSArray<NSLayoutConstraint *> *)cs { for (NSLayoutConstraint *c in cs) [self addConstraint:c]; }
- (void)removeConstraint:(NSLayoutConstraint *)c { c.active = NO; }
- (void)removeConstraints:(NSArray<NSLayoutConstraint *> *)cs { for (NSLayoutConstraint *c in cs) c.active = NO; }

- (NSView *)ancestorSharedWithView:(NSView *)view { return mbx_commonAncestor(self, view); }
- (BOOL)acceptsFirstMouse:(NSEvent *)event { return NO; }
- (BOOL)mouseDownCanMoveWindow { return !self.isOpaque; }

- (NSSize)intrinsicContentSize { return NSMakeSize(NSViewNoIntrinsicMetric, NSViewNoIntrinsicMetric); }
- (void)invalidateIntrinsicContentSize { mbx_scheduleLayout(); }
- (NSSize)fittingSize { return mbx_preferredSize(self); }

- (BOOL)needsLayout { return gScheduled; }
- (void)setNeedsLayout:(BOOL)flag { if (flag) mbx_scheduleLayout(); }
- (void)layout { mbx_solveChildren(self, nil); }
- (void)layoutSubtreeIfNeeded { mbx_layoutRoot(mbx_topAncestor(self)); }

- (BOOL)needsUpdateConstraints { return [objc_getAssociatedObject(self, kMBXNeedsUpdate) boolValue]; }
- (void)setNeedsUpdateConstraints:(BOOL)flag {
    objc_setAssociatedObject(self, kMBXNeedsUpdate, flag ? @YES : nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    if (flag) mbx_scheduleLayout();
}
- (void)updateConstraints {
}
- (void)updateConstraintsForSubtreeIfNeeded { mbx_updateConstraintsTree(self); }
@end

@implementation NSWindow (MacboxCompatLayout)
- (void)layoutIfNeeded { mbx_layoutRoot(self.contentView); }
@end

/* ================================================================ intrinsic sizes */
@implementation NSControl (MacboxCompatLayout)
- (NSSize)intrinsicContentSize {
    NSCell *cell = [self cell];
    if (!cell) return NSMakeSize(NSViewNoIntrinsicMetric, NSViewNoIntrinsicMetric);
    NSSize s = [cell cellSize];
    if (s.width <= 0 || s.width > 1e6) s.width = NSViewNoIntrinsicMetric;
    if (s.height <= 0 || s.height > 1e6) s.height = NSViewNoIntrinsicMetric;
    return NSMakeSize(ceil(s.width), ceil(s.height));
}
@end

@implementation NSTextField (MacboxCompatLayout)
- (NSSize)intrinsicContentSize {
    NSCell *cell = [self cell];
    CGFloat maxW = self.preferredMaxLayoutWidth;
    NSSize s = (maxW > 0 && cell.wraps) ? [cell cellSizeForBounds:NSMakeRect(0, 0, maxW, 1e5)] : [cell cellSize];
    return NSMakeSize(self.editable ? NSViewNoIntrinsicMetric : ceil(s.width), ceil(s.height));
}
@end

@implementation NSImageView (MacboxCompatLayout)
- (NSSize)intrinsicContentSize {
    NSImage *img = self.image;
    return img ? img.size : NSMakeSize(NSViewNoIntrinsicMetric, NSViewNoIntrinsicMetric);
}
@end

@implementation NSProgressIndicator (MacboxCompatLayout)
- (NSSize)intrinsicContentSize {
    return self.style == NSProgressIndicatorStyleSpinning ? NSMakeSize(32, 32) : NSMakeSize(NSViewNoIntrinsicMetric, 20);
}
@end

@implementation NSSlider (MacboxCompatLayout)
- (NSSize)intrinsicContentSize { return NSMakeSize(NSViewNoIntrinsicMetric, 21); }
@end

/* ================================================================ NSStackView */
@interface MBXStackState : NSObject {
@public
    NSUserInterfaceLayoutOrientation orientation;
    NSLayoutAttribute alignment;          /* NotAnAttribute = orientation default */
    NSStackViewDistribution distribution;
    CGFloat spacing;
    NSEdgeInsets insets;
    BOOL detachesHidden, arranging;
    NSMutableArray<NSView *> *arranged;
    NSMutableDictionary<NSValue *, NSNumber *> *customSpacing; /* key: valueWithNonretainedObject */
    NSLayoutPriority hugging[2];
}
@end
@implementation MBXStackState
@end

static const void *kMBXStack = &kMBXStack;
static MBXStackState *SS(NSStackView *s) {
    MBXStackState *st = objc_getAssociatedObject(s, kMBXStack);
    if (!st) {
        st = [MBXStackState new];
        st->orientation = NSUserInterfaceLayoutOrientationHorizontal;
        st->alignment = NSLayoutAttributeNotAnAttribute;
        st->distribution = NSStackViewDistributionGravityAreas;
        st->spacing = 8;
        st->detachesHidden = YES;
        st->arranged = [NSMutableArray array];
        st->customSpacing = [NSMutableDictionary dictionary];
        st->hugging[0] = st->hugging[1] = NSLayoutPriorityDefaultLow;
        objc_setAssociatedObject(s, kMBXStack, st, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    }
    return st;
}

static NSArray<NSView *> *mbx_visibleArranged(MBXStackState *st) {
    NSMutableArray *r = [NSMutableArray array];
    for (NSView *v in st->arranged) if (!(st->detachesHidden && v.hidden)) [r addObject:v];
    return r;
}

static CGFloat mbx_gapAfter(MBXStackState *st, NSView *v) {
    NSNumber *n = st->customSpacing[[NSValue valueWithNonretainedObject:v]];
    return n ? n.doubleValue : st->spacing;
}

static NSSize mbx_stackContentSize(NSStackView *s) {
    MBXStackState *st = SS(s);
    NSArray<NSView *> *views = mbx_visibleArranged(st);
    BOOL vert = st->orientation == NSUserInterfaceLayoutOrientationVertical;
    CGFloat main = 0, cross = 0;
    for (NSUInteger i = 0; i < views.count; i++) {
        NSSize p = mbx_preferredSize(views[i]);
        main += vert ? p.height : p.width;
        cross = MAX(cross, vert ? p.width : p.height);
        if (i + 1 < views.count) main += mbx_gapAfter(st, views[i]);
    }
    NSEdgeInsets in = st->insets;
    return vert ? NSMakeSize(cross + in.left + in.right, main + in.top + in.bottom)
                : NSMakeSize(main + in.left + in.right, cross + in.top + in.bottom);
}

static void mbx_arrangeStack(NSStackView *s) {
    MBXStackState *st = SS(s);
    if (st->arranging) return;
    st->arranging = YES;
    NSArray<NSView *> *views = mbx_visibleArranged(st);
    NSUInteger n = views.count;
    BOOL vert = st->orientation == NSUserInterfaceLayoutOrientationVertical;
    NSSize B = s.bounds.size;
    NSEdgeInsets in = st->insets;
    CGFloat axisLen = vert ? B.height - in.top - in.bottom : B.width - in.left - in.right;
    CGFloat crossLen = vert ? B.width - in.left - in.right : B.height - in.top - in.bottom;
    if (n == 0 || axisLen <= 0 || crossLen <= 0) { st->arranging = NO; return; }

    CGFloat mainSz[n], crossSz[n], gap[n];
    CGFloat sumMain = 0, sumGap = 0;
    for (NSUInteger i = 0; i < n; i++) {
        NSSize p = mbx_preferredSize(views[i]);
        mainSz[i] = vert ? p.height : p.width;
        crossSz[i] = vert ? p.width : p.height;
        gap[i] = i + 1 < n ? mbx_gapAfter(st, views[i]) : 0;
        sumMain += mainSz[i];
        sumGap += gap[i];
    }
    CGFloat avail = axisLen - sumGap;
    switch (st->distribution) {
    case NSStackViewDistributionFillEqually:
        for (NSUInteger i = 0; i < n; i++) mainSz[i] = MAX(0, avail / n);
        break;
    case NSStackViewDistributionFillProportionally:
        if (sumMain > 0) for (NSUInteger i = 0; i < n; i++) mainSz[i] = MAX(0, mainSz[i] * avail / sumMain);
        break;
    case NSStackViewDistributionFill: {
        /* Extra (or missing) space goes to the view that hugs least; ties go to the last one. */
        NSLayoutConstraintOrientation o = vert ? NSLayoutConstraintOrientationVertical : NSLayoutConstraintOrientationHorizontal;
        NSUInteger k = n - 1;
        float best = __FLT_MAX__;
        for (NSUInteger i = 0; i < n; i++) {
            float h = [views[i] contentHuggingPriorityForOrientation:o];
            if (h <= best) { best = h; k = i; }
        }
        mainSz[k] = MAX(0, mainSz[k] + avail - sumMain);
        break;
    }
    case NSStackViewDistributionEqualSpacing:
    case NSStackViewDistributionEqualCentering:
        if (n > 1) {
            CGFloat g = MAX(st->spacing, (axisLen - sumMain) / (n - 1));
            for (NSUInteger i = 0; i + 1 < n; i++) gap[i] = g;
        }
        break;
    default: /* gravity areas: pack from the leading/top edge */
        break;
    }

    NSLayoutAttribute align = st->alignment;
    if (align == NSLayoutAttributeNotAnAttribute) align = vert ? NSLayoutAttributeCenterX : NSLayoutAttributeCenterY;
    CGFloat cursor = vert ? in.top : in.left;
    for (NSUInteger i = 0; i < n; i++) {
        CGFloat cs = MIN(crossSz[i], crossLen), cpos;
        CGFloat start = vert ? in.left : in.top;
        switch (align) {
        case NSLayoutAttributeLeading: case NSLayoutAttributeLeft: case NSLayoutAttributeTop:
            cpos = start; break;
        case NSLayoutAttributeTrailing: case NSLayoutAttributeRight: case NSLayoutAttributeBottom:
        case NSLayoutAttributeLastBaseline: case NSLayoutAttributeFirstBaseline:
            cpos = start + crossLen - cs; break;
        case NSLayoutAttributeWidth: case NSLayoutAttributeHeight:
            cs = crossLen; cpos = start; break;
        default:
            cpos = start + (crossLen - cs) / 2; break;
        }
        /* top-down rect in the stack's bounds */
        NSRect td = vert ? NSMakeRect(cpos, cursor, cs, mainSz[i]) : NSMakeRect(cursor, cpos, mainSz[i], cs);
        if (!s.isFlipped) td.origin.y = B.height - td.origin.y - td.size.height;
        td = NSMakeRect(round(td.origin.x), round(td.origin.y), round(td.size.width), round(td.size.height));
        if (!NSEqualRects(td, views[i].frame)) {
            [views[i] setFrame:td];
            [views[i] setNeedsDisplay:YES];
        }
        cursor += mainSz[i] + gap[i];
    }
    for (NSView *v in st->arranged) if (st->detachesHidden && v.hidden) [v setFrame:NSZeroRect];
    st->arranging = NO;
}

@implementation NSStackView (MacboxCompatLayout)
+ (instancetype)stackViewWithViews:(NSArray<NSView *> *)views {
    NSStackView *s = [[self alloc] initWithFrame:NSZeroRect];
    for (NSView *v in views) [s addArrangedSubview:v];
    return s;
}
- (NSUserInterfaceLayoutOrientation)orientation { return SS(self)->orientation; }
- (void)setOrientation:(NSUserInterfaceLayoutOrientation)o { SS(self)->orientation = o; mbx_scheduleLayout(); }
- (NSLayoutAttribute)alignment {
    MBXStackState *st = SS(self);
    if (st->alignment != NSLayoutAttributeNotAnAttribute) return st->alignment;
    return st->orientation == NSUserInterfaceLayoutOrientationVertical ? NSLayoutAttributeCenterX : NSLayoutAttributeCenterY;
}
- (void)setAlignment:(NSLayoutAttribute)a { SS(self)->alignment = a; mbx_scheduleLayout(); }
- (NSStackViewDistribution)distribution { return SS(self)->distribution; }
- (void)setDistribution:(NSStackViewDistribution)d { SS(self)->distribution = d; mbx_scheduleLayout(); }
- (CGFloat)spacing { return SS(self)->spacing; }
- (void)setSpacing:(CGFloat)sp { SS(self)->spacing = sp; mbx_scheduleLayout(); }
- (NSEdgeInsets)edgeInsets { return SS(self)->insets; }
- (void)setEdgeInsets:(NSEdgeInsets)e { SS(self)->insets = e; mbx_scheduleLayout(); }
- (BOOL)detachesHiddenViews { return SS(self)->detachesHidden; }
- (void)setDetachesHiddenViews:(BOOL)d { SS(self)->detachesHidden = d; mbx_scheduleLayout(); }
- (NSArray<NSView *> *)arrangedSubviews { return [SS(self)->arranged copy]; }
- (NSArray<NSView *> *)views { return [SS(self)->arranged copy]; }

- (void)insertArrangedSubview:(NSView *)view atIndex:(NSInteger)index {
    MBXStackState *st = SS(self);
    [st->arranged removeObjectIdenticalTo:view];
    if (index < 0 || (NSUInteger)index > st->arranged.count) index = (NSInteger)st->arranged.count;
    [st->arranged insertObject:view atIndex:(NSUInteger)index];
    if (view.superview != self) [self addSubview:view];
    view.translatesAutoresizingMaskIntoConstraints = NO;
    mbx_arrangeStack(self);
    mbx_scheduleLayout();
}
- (void)addArrangedSubview:(NSView *)view { [self insertArrangedSubview:view atIndex:(NSInteger)SS(self)->arranged.count]; }
- (void)removeArrangedSubview:(NSView *)view {
    [SS(self)->arranged removeObjectIdenticalTo:view];
    mbx_scheduleLayout();
}
- (void)addView:(NSView *)view inGravity:(NSStackViewGravity)gravity { [self addArrangedSubview:view]; }
- (void)removeView:(NSView *)view {
    [self removeArrangedSubview:view];
    [view removeFromSuperview];
}
- (void)setCustomSpacing:(CGFloat)spacing afterView:(NSView *)view {
    SS(self)->customSpacing[[NSValue valueWithNonretainedObject:view]] = @(spacing);
    mbx_scheduleLayout();
}
- (CGFloat)customSpacingAfterView:(NSView *)view { return mbx_gapAfter(SS(self), view); }
- (void)setHuggingPriority:(NSLayoutPriority)p forOrientation:(NSLayoutConstraintOrientation)o { SS(self)->hugging[o ? 1 : 0] = p; }
- (NSLayoutPriority)huggingPriorityForOrientation:(NSLayoutConstraintOrientation)o { return SS(self)->hugging[o ? 1 : 0]; }

- (NSSize)intrinsicContentSize { return mbx_stackContentSize(self); }
- (void)layout {
    mbx_arrangeStack(self);
    mbx_solveChildren(self, SS(self)->arranged);
}
- (void)setFrameSize:(NSSize)size {
    [super setFrameSize:size];
    mbx_arrangeStack(self);
}
- (void)setFrame:(NSRect)frame {
    [super setFrame:frame];
    mbx_arrangeStack(self);
}
@end
