// MacboxUIKitLayout.m - compiled INTO UIKit.framework by runtime/uikit/build-uikit.sh.
//
// Auto Layout for Darling's UIKit (0f49f030): NSLayoutConstraint (as a category on the stub class
// Darling's Foundation exports), NSLayoutAnchor / NSLayoutXAxisAnchor / NSLayoutYAxisAnchor /
// NSLayoutDimension, UILayoutGuide (custom, safe area, layout margins, readable content),
// intrinsic content size with hugging and compression resistance, and UIStackView.
// Clean-room, from Apple's public documentation of the API and from the published Cassowary
// algorithm (Badros, Borning, Stuckey: "The Cassowary Linear Arithmetic Constraint Solving
// Algorithm", ACM TOCHI 2001): the solver below is an incremental simplex in that formulation,
// with a dense tableau (screens have tens of views, so rows of a few hundred doubles).
//
// Model. Every view or guide that takes part gets four variables in the window's coordinate space:
// x, y (top-left, ignoring scroll offsets), w, h. Views with translatesAutoresizingMaskIntoConstraints
// = YES (and the window) are pinned to their frames by required rows; guides are pinned to their
// owning view; views with NO are free and their frames are written back after the solve. User
// constraints are added as non-required rows whose error variables are weighted by priority
// (1000 -> 1e9, p < 1000 -> 10^(8p/1000)), so a conflict never aborts the solve: the
// lower-priority side gives. Intrinsic content size adds w >= iw at the compression-resistance
// priority and w <= iw at the hugging priority (same for h).
//
// The solve runs inside the update pass (MacboxUIKitView.m) for each window that has
// constraint-based views; MACBOX_UIKIT_TRACE=layout prints the frames it assigns.
#import "MacboxUIKitInternal.h"
#import <UIKit/NSLayoutConstraint.h>
#import <UIKit/UIStackView.h>
#import <UIKit/UISwitch.h>
#import <float.h>

// =============================================================================================
// Dense simplex in Cassowary's formulation.
enum { SYM_EXT = 'e', SYM_SLACK = 's', SYM_ERROR = 'r', SYM_DUMMY = 'd' };
#define MB_EPS 1e-8

typedef struct MBRow { double constant; double *c; } MBRow;

typedef struct MBSolver {
	int nsym, cap;
	char *type;
	MBRow **basic;       // basic[s]: the row whose basic variable is s, or NULL
	int *list, nlist;    // basic symbols in insertion order
	MBRow objective;
	MBRow *artificial;
	int failed;
} MBSolver;

static MBRow *rowNew(MBSolver *S) { MBRow *r = calloc(1, sizeof *r); r->c = calloc(S->cap, sizeof(double)); return r; }
static MBRow *rowCopy(MBSolver *S, MBRow *src) { MBRow *r = rowNew(S); r->constant = src->constant; memcpy(r->c, src->c, sizeof(double) * S->cap); return r; }
static void rowFree(MBRow *r) { if (r) { free(r->c); free(r); } }
static void rowAdd(MBSolver *S, MBRow *dst, MBRow *src, double coef)
{
	dst->constant += src->constant * coef;
	for (int j = 0; j < S->nsym; j++) {
		if (src->c[j] == 0) continue;
		double v = dst->c[j] + src->c[j] * coef;
		dst->c[j] = fabs(v) < MB_EPS ? 0 : v;
	}
}
static void rowSolveFor(MBSolver *S, MBRow *r, int sym)
{
	double k = -1.0 / r->c[sym];
	r->c[sym] = 0;
	r->constant *= k;
	for (int j = 0; j < S->nsym; j++) if (r->c[j] != 0) r->c[j] *= k;
}
static void rowSolveForPair(MBSolver *S, MBRow *r, int lhs, int rhs)
{
	r->c[lhs] += -1.0;
	if (fabs(r->c[lhs]) < MB_EPS) r->c[lhs] = 0;
	rowSolveFor(S, r, rhs);
}
static int symNew(MBSolver *S, char t)
{
	if (S->nsym >= S->cap) { S->failed = 1; return S->cap - 1; }
	S->type[S->nsym] = t;
	return S->nsym++;
}
static void basicSet(MBSolver *S, int sym, MBRow *r) { S->basic[sym] = r; S->list[S->nlist++] = sym; }
static void basicRemove(MBSolver *S, int sym)
{
	S->basic[sym] = NULL;
	for (int i = 0; i < S->nlist; i++) if (S->list[i] == sym) { S->list[i] = S->list[--S->nlist]; break; }
}
static void substitute(MBSolver *S, int sym, MBRow *row)
{
	for (int i = 0; i < S->nlist; i++) {
		MBRow *r = S->basic[S->list[i]];
		double k = r->c[sym];
		if (k != 0) { r->c[sym] = 0; rowAdd(S, r, row, k); }
	}
	double k = S->objective.c[sym];
	if (k != 0) { S->objective.c[sym] = 0; rowAdd(S, &S->objective, row, k); }
	if (S->artificial) {
		k = S->artificial->c[sym];
		if (k != 0) { S->artificial->c[sym] = 0; rowAdd(S, S->artificial, row, k); }
	}
}
static void optimize(MBSolver *S, MBRow *obj)
{
	for (int iter = 0; iter < 20000; iter++) {
		int entering = -1;
		for (int j = 0; j < S->nsym; j++) if (S->type[j] != SYM_DUMMY && obj->c[j] < -MB_EPS) { entering = j; break; }
		if (entering < 0) return;
		int leaving = -1; double ratio = DBL_MAX;
		for (int i = 0; i < S->nlist; i++) {
			int b = S->list[i];
			if (S->type[b] == SYM_EXT) continue;
			double t = S->basic[b]->c[entering];
			if (t < -MB_EPS) {
				double r = -S->basic[b]->constant / t;
				if (r < ratio - 1e-12 || (fabs(r - ratio) <= 1e-12 && b < leaving)) { ratio = r; leaving = b; }
			}
		}
		if (leaving < 0) { S->failed = 2; return; } // unbounded objective: cannot happen with error variables
		MBRow *r = S->basic[leaving];
		basicRemove(S, leaving);
		rowSolveForPair(S, r, leaving, entering);
		substitute(S, entering, r);
		basicSet(S, entering, r);
	}
	S->failed = 3;
}
static int addWithArtificial(MBSolver *S, MBRow *row)
{
	int art = symNew(S, SYM_SLACK);
	basicSet(S, art, rowCopy(S, row));
	S->artificial = rowCopy(S, row);
	optimize(S, S->artificial);
	int ok = fabs(S->artificial->constant) < 1e-6;
	rowFree(S->artificial); S->artificial = NULL;
	MBRow *r = S->basic[art];
	if (r) {
		basicRemove(S, art);
		int empty = 1;
		for (int j = 0; j < S->nsym; j++) if (r->c[j] != 0) { empty = 0; break; }
		if (empty) { rowFree(r); r = NULL; }
		else {
			int entering = -1;
			for (int j = 0; j < S->nsym; j++) if (r->c[j] != 0 && (S->type[j] == SYM_SLACK || S->type[j] == SYM_ERROR)) { entering = j; break; }
			if (entering < 0) { rowFree(r); return 0; }
			rowSolveForPair(S, r, art, entering);
			substitute(S, entering, r);
			basicSet(S, entering, r);
		}
	}
	for (int i = 0; i < S->nlist; i++) S->basic[S->list[i]]->c[art] = 0;
	S->objective.c[art] = 0;
	return ok;
}

// A linear expression over external symbols: sum(coef * sym) + constant.
typedef struct MBExpr { int n; int sym[24]; double coef[24]; double constant; } MBExpr;
static void exprAdd(MBExpr *e, int sym, double k)
{
	if (k == 0) return;
	for (int i = 0; i < e->n; i++) if (e->sym[i] == sym) { e->coef[i] += k; return; }
	if (e->n < 24) { e->sym[e->n] = sym; e->coef[e->n] = k; e->n++; }
}

// op: 0 ==, -1 <=, +1 >= (expr op 0). required: exact, otherwise error variables weighted by strength.
static int solverAdd(MBSolver *S, MBExpr *e, int op, int required, double strength)
{
	MBRow *row = rowNew(S);
	row->constant = e->constant;
	for (int i = 0; i < e->n; i++) {
		int s = e->sym[i]; double k = e->coef[i];
		if (fabs(k) < MB_EPS) continue;
		if (S->basic[s]) rowAdd(S, row, S->basic[s], k);
		else { row->c[s] += k; if (fabs(row->c[s]) < MB_EPS) row->c[s] = 0; }
	}
	int marker = -1, other = -1;
	if (op != 0) {
		double k = op < 0 ? 1.0 : -1.0;
		marker = symNew(S, SYM_SLACK);
		row->c[marker] = k;
		if (!required) {
			other = symNew(S, SYM_ERROR);
			row->c[other] = -k;
			S->objective.c[other] += strength;
		}
	} else if (!required) {
		marker = symNew(S, SYM_ERROR);
		other = symNew(S, SYM_ERROR);
		row->c[marker] = -1; row->c[other] = 1;
		S->objective.c[marker] += strength; S->objective.c[other] += strength;
	} else {
		marker = symNew(S, SYM_DUMMY);
		row->c[marker] = 1;
	}
	if (S->failed) { rowFree(row); return 0; }
	if (row->constant < 0) { row->constant = -row->constant; for (int j = 0; j < S->nsym; j++) if (row->c[j] != 0) row->c[j] = -row->c[j]; }
	// choose the subject
	int subject = -1;
	for (int j = 0; j < S->nsym; j++) if (row->c[j] != 0 && S->type[j] == SYM_EXT) { subject = j; break; }
	if (subject < 0 && (S->type[marker] == SYM_SLACK || S->type[marker] == SYM_ERROR) && row->c[marker] < 0) subject = marker;
	if (subject < 0 && other >= 0 && (S->type[other] == SYM_SLACK || S->type[other] == SYM_ERROR) && row->c[other] < 0) subject = other;
	if (subject < 0) {
		int allDummies = 1;
		for (int j = 0; j < S->nsym; j++) if (row->c[j] != 0 && S->type[j] != SYM_DUMMY) { allDummies = 0; break; }
		if (allDummies) {
			if (fabs(row->constant) > 1e-6) { rowFree(row); return 0; } // unsatisfiable required row: dropped
			subject = marker;
		}
	}
	if (subject < 0) {
		int ok = addWithArtificial(S, row);
		rowFree(row);
		if (!ok) return 0;
	} else {
		rowSolveFor(S, row, subject);
		substitute(S, subject, row);
		basicSet(S, subject, row);
	}
	optimize(S, &S->objective);
	return 1;
}

static double solverValue(MBSolver *S, int sym) { return S->basic[sym] ? S->basic[sym]->constant : 0; }

// =============================================================================================
// NSLayoutConstraint state (the class is Darling Foundation's stub; this is a category).
@interface MBConstraintState : NSObject {
@public
	__weak id first, second;
	NSLayoutAttribute a1, a2;
	NSLayoutRelation rel;
	CGFloat mult, constant;
	UILayoutPriority priority;
	BOOL active, archived;
	NSString *identifier;
	__weak UIView *installedOn;
}
@end
@implementation MBConstraintState
@end
static char kConsKey;
static MBConstraintState *MBCons(NSLayoutConstraint *c)
{
	MBConstraintState *s = objc_getAssociatedObject(c, &kConsKey);
	if (s == nil) { s = [MBConstraintState new]; s->mult = 1; s->priority = 1000; objc_setAssociatedObject(c, &kConsKey, s, OBJC_ASSOCIATION_RETAIN_NONATOMIC); }
	return s;
}

@interface UILayoutGuide ()
@property (nonatomic) int macbox_kind; // 0 custom, 1 safe area, 2 layout margins, 3 readable content
@property (nonatomic) CGRect macbox_frame;
@end

static UIView *MBItemView(id item)
{
	if ([item isKindOfClass:[UIView class]]) return item;
	if ([item isKindOfClass:[UILayoutGuide class]]) return [(UILayoutGuide *)item owningView];
	return nil;
}

static UIView *MBCommonAncestor(UIView *a, UIView *b)
{
	if (b == nil) return a;
	for (NSView *p = a; p != nil; p = [p superview])
		if ([p isKindOfClass:[UIView class]] && (p == b || [b isDescendantOf:p])) return (UIView *)p;
	return nil;
}

static void MBInstall(NSLayoutConstraint *c, UIView *on)
{
	MBConstraintState *s = MBCons(c);
	if (s->active && s->installedOn) [MBState(s->installedOn)->constraints removeObjectIdenticalTo:c];
	if (on == nil) {
		UIView *v1 = MBItemView(s->first), *v2 = MBItemView(s->second);
		on = MBCommonAncestor(v1, v2) ?: v1;
	}
	if (on == nil) return;
	MBViewState *vs = MBState(on);
	if (vs->constraints == nil) vs->constraints = [NSMutableArray array];
	if (![vs->constraints containsObject:c]) [vs->constraints addObject:c];
	s->installedOn = on;
	s->active = YES;
	[on setNeedsLayout];
	MacboxUIKitScheduleUpdate();
}
static void MBUninstall(NSLayoutConstraint *c)
{
	MBConstraintState *s = MBCons(c);
	if (!s->active) return;
	UIView *on = s->installedOn;
	if (on) { [MBState(on)->constraints removeObjectIdenticalTo:c]; [on setNeedsLayout]; }
	s->active = NO;
	s->installedOn = nil;
	MacboxUIKitScheduleUpdate();
}

static void MBPrepareItem(id item)
{
	if ([item isKindOfClass:[UIView class]] && ![item isKindOfClass:[UIWindow class]]) {
		// UIKit does not flip this flag for you, but views created in code that take part in
		// constraints almost always set it; leave it as the app set it.
		(void)item;
	}
}

@implementation NSLayoutConstraint (MacboxUIKit)
+ (instancetype)constraintWithItem:(id)v1 attribute:(NSLayoutAttribute)a1 relatedBy:(NSLayoutRelation)rel
                            toItem:(id)v2 attribute:(NSLayoutAttribute)a2 multiplier:(CGFloat)m constant:(CGFloat)c
{
	if (v1 == nil) [NSException raise:NSInvalidArgumentException format:@"NSLayoutConstraint: firstItem must not be nil"];
	NSLayoutConstraint *k = [[self alloc] init];
	MBConstraintState *s = MBCons(k);
	s->first = v1; s->second = v2; s->a1 = a1; s->a2 = v2 ? a2 : NSLayoutAttributeNotAnAttribute;
	s->rel = rel; s->mult = m; s->constant = c;
	MBPrepareItem(v1); MBPrepareItem(v2);
	return k;
}
+ (void)activateConstraints:(NSArray *)cs { for (NSLayoutConstraint *c in cs) [c setActive:YES]; }
+ (void)deactivateConstraints:(NSArray *)cs { for (NSLayoutConstraint *c in cs) [c setActive:NO]; }
- (id)firstItem { return MBCons(self)->first; }
- (id)secondItem { return MBCons(self)->second; }
- (NSLayoutAttribute)firstAttribute { return MBCons(self)->a1; }
- (NSLayoutAttribute)secondAttribute { return MBCons(self)->a2; }
- (NSLayoutRelation)relation { return MBCons(self)->rel; }
- (CGFloat)multiplier { return MBCons(self)->mult; }
- (CGFloat)constant { return MBCons(self)->constant; }
- (void)setConstant:(CGFloat)c
{
	MBConstraintState *s = MBCons(self);
	if (s->constant == c) return;
	s->constant = c;
	if (s->active) { [s->installedOn setNeedsLayout]; MacboxUIKitScheduleUpdate(); }
}
- (UILayoutPriority)priority { return MBCons(self)->priority; }
- (void)setPriority:(UILayoutPriority)p
{
	MBConstraintState *s = MBCons(self);
	s->priority = p < 1 ? 1 : (p > 1000 ? 1000 : p);
	if (s->active) MacboxUIKitScheduleUpdate();
}
- (BOOL)isActive { return MBCons(self)->active; }
- (void)setActive:(BOOL)a { if (a) MBInstall(self, nil); else MBUninstall(self); }
- (NSString *)identifier { return MBCons(self)->identifier; }
- (void)setIdentifier:(NSString *)i { MBCons(self)->identifier = [i copy]; }
- (BOOL)shouldBeArchived { return MBCons(self)->archived; }
- (void)setShouldBeArchived:(BOOL)v { MBCons(self)->archived = v; }
- (NSLayoutAnchor *)firstAnchor { return nil; }
- (NSLayoutAnchor *)secondAnchor { return nil; }
- (NSString *)description
{
	MBConstraintState *s = MBCons(self);
	return [NSString stringWithFormat:@"<NSLayoutConstraint %s.%ld %s %s.%ld * %g + %g @%g>", object_getClassName(s->first), (long)s->a1,
		s->rel == 0 ? "==" : (s->rel < 0 ? "<=" : ">="), s->second ? object_getClassName(s->second) : "nil", (long)s->a2, s->mult, s->constant, s->priority];
}

// Visual Format Language: the common subset ("H:|-[a]-8-[b(==100)]-|", "V:|-20-[a(44)]").
+ (NSArray *)constraintsWithVisualFormat:(NSString *)format options:(NSLayoutFormatOptions)opts metrics:(NSDictionary *)metrics views:(NSDictionary *)views
{
	NSMutableArray *out = [NSMutableArray array];
	NSString *f = [format stringByReplacingOccurrencesOfString:@" " withString:@""];
	BOOL vertical = NO;
	if ([f hasPrefix:@"V:"]) { vertical = YES; f = [f substringFromIndex:2]; }
	else if ([f hasPrefix:@"H:"]) f = [f substringFromIndex:2];
	NSLayoutAttribute lead = vertical ? NSLayoutAttributeTop : NSLayoutAttributeLeading;
	NSLayoutAttribute trail = vertical ? NSLayoutAttributeBottom : NSLayoutAttributeTrailing;
	NSLayoutAttribute size = vertical ? NSLayoutAttributeHeight : NSLayoutAttributeWidth;
	NSScanner *sc = [NSScanner scannerWithString:f];
	id prev = nil; BOOL prevIsSuper = NO; CGFloat gap = NAN; BOOL haveGap = NO;
	CGFloat (^num)(NSString *) = ^CGFloat(NSString *t) { id m = metrics[t]; return m ? [m doubleValue] : [t doubleValue]; };
	while (![sc isAtEnd]) {
		if ([sc scanString:@"|" intoString:NULL]) {
			if (prev) { // trailing superview edge
				UIView *sup = MBSuperUIView(prev);
				CGFloat g = haveGap ? (isnan(gap) ? 8 : gap) : 0;
				if (sup) [out addObject:[NSLayoutConstraint constraintWithItem:sup attribute:trail relatedBy:NSLayoutRelationEqual toItem:prev attribute:trail multiplier:1 constant:g]];
			}
			prevIsSuper = YES; haveGap = NO; gap = NAN;
			continue;
		}
		if ([sc scanString:@"-" intoString:NULL]) {
			haveGap = YES; gap = NAN;
			NSString *t = nil;
			if ([sc scanCharactersFromSet:[NSCharacterSet characterSetWithCharactersInString:@"0123456789.abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ_"] intoString:&t]) {
				gap = num(t);
				[sc scanString:@"-" intoString:NULL];
			}
			continue;
		}
		if ([sc scanString:@"[" intoString:NULL]) {
			NSString *name = nil, *pred = nil;
			[sc scanCharactersFromSet:[NSCharacterSet characterSetWithCharactersInString:@"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_"] intoString:&name];
			if ([sc scanString:@"(" intoString:NULL]) { [sc scanUpToString:@")" intoString:&pred]; [sc scanString:@")" intoString:NULL]; }
			[sc scanString:@"]" intoString:NULL];
			id v = views[name];
			if (v == nil) [NSException raise:NSInvalidArgumentException format:@"Unknown view %@ in visual format", name];
			if (pred) {
				for (NSString *p in [pred componentsSeparatedByString:@","]) {
					NSLayoutRelation r = NSLayoutRelationEqual; NSString *q = p;
					if ([q hasPrefix:@">="]) { r = NSLayoutRelationGreaterThanOrEqual; q = [q substringFromIndex:2]; }
					else if ([q hasPrefix:@"<="]) { r = NSLayoutRelationLessThanOrEqual; q = [q substringFromIndex:2]; }
					else if ([q hasPrefix:@"=="]) q = [q substringFromIndex:2];
					NSString *prio = nil; NSRange at = [q rangeOfString:@"@"];
					if (at.location != NSNotFound) { prio = [q substringFromIndex:at.location + 1]; q = [q substringToIndex:at.location]; }
					NSLayoutConstraint *k;
					if (views[q]) k = [NSLayoutConstraint constraintWithItem:v attribute:size relatedBy:r toItem:views[q] attribute:size multiplier:1 constant:0];
					else k = [NSLayoutConstraint constraintWithItem:v attribute:size relatedBy:r toItem:nil attribute:NSLayoutAttributeNotAnAttribute multiplier:1 constant:num(q)];
					if (prio) [k setPriority:num(prio)];
					[out addObject:k];
				}
			}
			CGFloat g = haveGap ? (isnan(gap) ? 8 : gap) : 0;
			if (prevIsSuper) {
				UIView *sup = MBSuperUIView(v);
				if (sup) [out addObject:[NSLayoutConstraint constraintWithItem:v attribute:lead relatedBy:NSLayoutRelationEqual toItem:sup attribute:lead multiplier:1 constant:g]];
			} else if (prev && (haveGap || 1)) {
				[out addObject:[NSLayoutConstraint constraintWithItem:v attribute:lead relatedBy:NSLayoutRelationEqual toItem:prev attribute:trail multiplier:1 constant:g]];
			}
			prev = v; prevIsSuper = NO; haveGap = NO; gap = NAN;
			continue;
		}
		[sc setScanLocation:[sc scanLocation] + 1]; // skip anything unsupported
	}
	return out;
}
@end

// =============================================================================================
// Foundation's NSLayoutAnchor is a stub class: the anchor's item and attribute live in an
// associated object.
@interface MBAnchorState : NSObject {
@public
	__weak id item;
	NSLayoutAttribute attr;
}
@end
@implementation MBAnchorState
@end
static char kAnchorKey;
@interface NSLayoutAnchor (MacboxInit)
- (instancetype)initWithMacboxItem:(id)item attribute:(NSLayoutAttribute)attr;
- (NSLayoutConstraint *)mb:(NSLayoutRelation)r to:(NSLayoutAnchor *)a mult:(CGFloat)m constant:(CGFloat)c;
@end
@implementation NSLayoutAnchor (MacboxUIKit)
- (instancetype)initWithMacboxItem:(id)item attribute:(NSLayoutAttribute)attr
{
	self = [self init];
	if (self) { MBAnchorState *s = [MBAnchorState new]; s->item = item; s->attr = attr; objc_setAssociatedObject(self, &kAnchorKey, s, OBJC_ASSOCIATION_RETAIN_NONATOMIC); }
	return self;
}
- (id)item { MBAnchorState *s = objc_getAssociatedObject(self, &kAnchorKey); return s ? s->item : nil; }
- (NSLayoutAttribute)attribute { MBAnchorState *s = objc_getAssociatedObject(self, &kAnchorKey); return s ? s->attr : NSLayoutAttributeNotAnAttribute; }
- (NSLayoutConstraint *)mb:(NSLayoutRelation)r to:(NSLayoutAnchor *)a mult:(CGFloat)m constant:(CGFloat)c
{
	return [NSLayoutConstraint constraintWithItem:[self item] attribute:[self attribute] relatedBy:r toItem:a ? [a item] : nil
	                                    attribute:a ? [a attribute] : NSLayoutAttributeNotAnAttribute multiplier:m constant:c];
}
- (NSLayoutConstraint *)constraintEqualToAnchor:(NSLayoutAnchor *)a { return [self mb:NSLayoutRelationEqual to:a mult:1 constant:0]; }
- (NSLayoutConstraint *)constraintGreaterThanOrEqualToAnchor:(NSLayoutAnchor *)a { return [self mb:NSLayoutRelationGreaterThanOrEqual to:a mult:1 constant:0]; }
- (NSLayoutConstraint *)constraintLessThanOrEqualToAnchor:(NSLayoutAnchor *)a { return [self mb:NSLayoutRelationLessThanOrEqual to:a mult:1 constant:0]; }
- (NSLayoutConstraint *)constraintEqualToAnchor:(NSLayoutAnchor *)a constant:(CGFloat)c { return [self mb:NSLayoutRelationEqual to:a mult:1 constant:c]; }
- (NSLayoutConstraint *)constraintGreaterThanOrEqualToAnchor:(NSLayoutAnchor *)a constant:(CGFloat)c { return [self mb:NSLayoutRelationGreaterThanOrEqual to:a mult:1 constant:c]; }
- (NSLayoutConstraint *)constraintLessThanOrEqualToAnchor:(NSLayoutAnchor *)a constant:(CGFloat)c { return [self mb:NSLayoutRelationLessThanOrEqual to:a mult:1 constant:c]; }
@end
@implementation NSLayoutXAxisAnchor
- (NSLayoutConstraint *)constraintEqualToSystemSpacingAfterAnchor:(NSLayoutXAxisAnchor *)a multiplier:(CGFloat)m { return [self mb:NSLayoutRelationEqual to:a mult:1 constant:8 * m]; }
- (NSLayoutConstraint *)constraintGreaterThanOrEqualToSystemSpacingAfterAnchor:(NSLayoutXAxisAnchor *)a multiplier:(CGFloat)m { return [self mb:NSLayoutRelationGreaterThanOrEqual to:a mult:1 constant:8 * m]; }
@end
@implementation NSLayoutYAxisAnchor
- (NSLayoutConstraint *)constraintEqualToSystemSpacingBelowAnchor:(NSLayoutYAxisAnchor *)a multiplier:(CGFloat)m { return [self mb:NSLayoutRelationEqual to:a mult:1 constant:8 * m]; }
- (NSLayoutConstraint *)constraintGreaterThanOrEqualToSystemSpacingBelowAnchor:(NSLayoutYAxisAnchor *)a multiplier:(CGFloat)m { return [self mb:NSLayoutRelationGreaterThanOrEqual to:a mult:1 constant:8 * m]; }
@end
@implementation NSLayoutDimension (MacboxUIKit)
- (NSLayoutConstraint *)constraintEqualToConstant:(CGFloat)c { return [self mb:NSLayoutRelationEqual to:nil mult:1 constant:c]; }
- (NSLayoutConstraint *)constraintGreaterThanOrEqualToConstant:(CGFloat)c { return [self mb:NSLayoutRelationGreaterThanOrEqual to:nil mult:1 constant:c]; }
- (NSLayoutConstraint *)constraintLessThanOrEqualToConstant:(CGFloat)c { return [self mb:NSLayoutRelationLessThanOrEqual to:nil mult:1 constant:c]; }
- (NSLayoutConstraint *)constraintEqualToAnchor:(NSLayoutDimension *)a multiplier:(CGFloat)m { return [self mb:NSLayoutRelationEqual to:a mult:m constant:0]; }
- (NSLayoutConstraint *)constraintGreaterThanOrEqualToAnchor:(NSLayoutDimension *)a multiplier:(CGFloat)m { return [self mb:NSLayoutRelationGreaterThanOrEqual to:a mult:m constant:0]; }
- (NSLayoutConstraint *)constraintLessThanOrEqualToAnchor:(NSLayoutDimension *)a multiplier:(CGFloat)m { return [self mb:NSLayoutRelationLessThanOrEqual to:a mult:m constant:0]; }
- (NSLayoutConstraint *)constraintEqualToAnchor:(NSLayoutDimension *)a multiplier:(CGFloat)m constant:(CGFloat)c { return [self mb:NSLayoutRelationEqual to:a mult:m constant:c]; }
- (NSLayoutConstraint *)constraintGreaterThanOrEqualToAnchor:(NSLayoutDimension *)a multiplier:(CGFloat)m constant:(CGFloat)c { return [self mb:NSLayoutRelationGreaterThanOrEqual to:a mult:m constant:c]; }
- (NSLayoutConstraint *)constraintLessThanOrEqualToAnchor:(NSLayoutDimension *)a multiplier:(CGFloat)m constant:(CGFloat)c { return [self mb:NSLayoutRelationLessThanOrEqual to:a mult:m constant:c]; }
@end

static id MBAnchor(id item, NSLayoutAttribute a)
{
	Class c = (a == NSLayoutAttributeWidth || a == NSLayoutAttributeHeight) ? [NSLayoutDimension class]
	        : (a == NSLayoutAttributeTop || a == NSLayoutAttributeBottom || a == NSLayoutAttributeCenterY ||
	           a == NSLayoutAttributeFirstBaseline || a == NSLayoutAttributeLastBaseline) ? [NSLayoutYAxisAnchor class]
	        : [NSLayoutXAxisAnchor class];
	return [[c alloc] initWithMacboxItem:item attribute:a];
}

// =============================================================================================
@implementation UILayoutGuide {
	__weak UIView *_owner;
	NSString *_identifier;
}
- (CGRect)layoutFrame { return self.macbox_frame; }
- (UIView *)owningView { return _owner; }
- (void)setOwningView:(UIView *)v { _owner = v; }
- (NSString *)identifier { return _identifier ?: @""; }
- (void)setIdentifier:(NSString *)i { _identifier = [i copy]; }
- (NSLayoutXAxisAnchor *)leadingAnchor { return MBAnchor(self, NSLayoutAttributeLeading); }
- (NSLayoutXAxisAnchor *)trailingAnchor { return MBAnchor(self, NSLayoutAttributeTrailing); }
- (NSLayoutXAxisAnchor *)leftAnchor { return MBAnchor(self, NSLayoutAttributeLeft); }
- (NSLayoutXAxisAnchor *)rightAnchor { return MBAnchor(self, NSLayoutAttributeRight); }
- (NSLayoutYAxisAnchor *)topAnchor { return MBAnchor(self, NSLayoutAttributeTop); }
- (NSLayoutYAxisAnchor *)bottomAnchor { return MBAnchor(self, NSLayoutAttributeBottom); }
- (NSLayoutDimension *)widthAnchor { return MBAnchor(self, NSLayoutAttributeWidth); }
- (NSLayoutDimension *)heightAnchor { return MBAnchor(self, NSLayoutAttributeHeight); }
- (NSLayoutXAxisAnchor *)centerXAnchor { return MBAnchor(self, NSLayoutAttributeCenterX); }
- (NSLayoutYAxisAnchor *)centerYAnchor { return MBAnchor(self, NSLayoutAttributeCenterY); }
@end

static UILayoutGuide *MBSystemGuide(UIView *v, int kind)
{
	MBViewState *s = MBState(v);
	UILayoutGuide *g = kind == 1 ? s->safeAreaGuide : s->marginsGuide;
	if (kind == 3) { // readable content: kept among the layout guides
		for (UILayoutGuide *x in s->layoutGuides) if (x.macbox_kind == 3) return x;
	}
	if (g == nil) {
		g = [UILayoutGuide new];
		g.owningView = v;
		g.macbox_kind = kind;
		g.identifier = kind == 1 ? @"UIViewSafeAreaLayoutGuide" : (kind == 2 ? @"UIViewLayoutMarginsGuide" : @"UIViewReadableContentGuide");
		if (kind == 1) s->safeAreaGuide = g;
		else if (kind == 2) s->marginsGuide = g;
		else { if (!s->layoutGuides) s->layoutGuides = [NSMutableArray array]; [s->layoutGuides addObject:g]; }
	}
	return g;
}

@implementation UIView (MacboxAutoLayout)
- (NSLayoutXAxisAnchor *)leadingAnchor { return MBAnchor(self, NSLayoutAttributeLeading); }
- (NSLayoutXAxisAnchor *)trailingAnchor { return MBAnchor(self, NSLayoutAttributeTrailing); }
- (NSLayoutXAxisAnchor *)leftAnchor { return MBAnchor(self, NSLayoutAttributeLeft); }
- (NSLayoutXAxisAnchor *)rightAnchor { return MBAnchor(self, NSLayoutAttributeRight); }
- (NSLayoutYAxisAnchor *)topAnchor { return MBAnchor(self, NSLayoutAttributeTop); }
- (NSLayoutYAxisAnchor *)bottomAnchor { return MBAnchor(self, NSLayoutAttributeBottom); }
- (NSLayoutDimension *)widthAnchor { return MBAnchor(self, NSLayoutAttributeWidth); }
- (NSLayoutDimension *)heightAnchor { return MBAnchor(self, NSLayoutAttributeHeight); }
- (NSLayoutXAxisAnchor *)centerXAnchor { return MBAnchor(self, NSLayoutAttributeCenterX); }
- (NSLayoutYAxisAnchor *)centerYAnchor { return MBAnchor(self, NSLayoutAttributeCenterY); }
- (NSLayoutYAxisAnchor *)firstBaselineAnchor { return MBAnchor(self, NSLayoutAttributeFirstBaseline); }
- (NSLayoutYAxisAnchor *)lastBaselineAnchor { return MBAnchor(self, NSLayoutAttributeLastBaseline); }
- (UILayoutGuide *)safeAreaLayoutGuide { return MBSystemGuide(self, 1); }
- (UILayoutGuide *)layoutMarginsGuide { return MBSystemGuide(self, 2); }
- (UILayoutGuide *)readableContentGuide { return MBSystemGuide(self, 3); }
- (NSArray *)constraints { MBViewState *s = MBStateIfAny(self); return s && s->constraints ? [s->constraints copy] : @[]; }
- (void)addConstraint:(NSLayoutConstraint *)c { MBInstall(c, self); }
- (void)addConstraints:(NSArray *)cs { for (NSLayoutConstraint *c in cs) MBInstall(c, self); }
- (void)removeConstraint:(NSLayoutConstraint *)c { MBUninstall(c); }
- (void)removeConstraints:(NSArray *)cs { for (NSLayoutConstraint *c in [cs copy]) MBUninstall(c); }
- (NSArray *)layoutGuides
{
	MBViewState *s = MBStateIfAny(self);
	NSMutableArray *a = [NSMutableArray array];
	if (s) for (UILayoutGuide *g in s->layoutGuides) if (g.macbox_kind == 0) [a addObject:g];
	return a;
}
- (void)addLayoutGuide:(UILayoutGuide *)g
{
	MBViewState *s = MBState(self);
	if (!s->layoutGuides) s->layoutGuides = [NSMutableArray array];
	if (![s->layoutGuides containsObject:g]) [s->layoutGuides addObject:g];
	g.owningView = self;
}
- (void)removeLayoutGuide:(UILayoutGuide *)g { [MBState(self)->layoutGuides removeObjectIdenticalTo:g]; g.owningView = nil; }
- (UILayoutPriority)contentHuggingPriorityForAxis:(UILayoutConstraintAxis)a
{
	MBViewState *s = MBStateIfAny(self);
	if (s && s->hugSet[a ? 1 : 0]) return s->hug[a ? 1 : 0];
	return ([self isKindOfClass:[UISwitch class]] || [self isKindOfClass:[UIStepper class]] || [self isKindOfClass:[UIActivityIndicatorView class]]) ? 750 : 250;
}
- (void)setContentHuggingPriority:(UILayoutPriority)p forAxis:(UILayoutConstraintAxis)a { MBViewState *s = MBState(self); s->hug[a ? 1 : 0] = p; s->hugSet[a ? 1 : 0] = YES; [self setNeedsLayout]; }
- (UILayoutPriority)contentCompressionResistancePriorityForAxis:(UILayoutConstraintAxis)a { MBViewState *s = MBStateIfAny(self); return s && s->crSet[a ? 1 : 0] ? s->cr[a ? 1 : 0] : 750; }
- (void)setContentCompressionResistancePriority:(UILayoutPriority)p forAxis:(UILayoutConstraintAxis)a { MBViewState *s = MBState(self); s->cr[a ? 1 : 0] = p; s->crSet[a ? 1 : 0] = YES; [self setNeedsLayout]; }
- (void)setNeedsUpdateConstraints { [self setNeedsLayout]; }
- (void)updateConstraintsIfNeeded {}
- (void)updateConstraints {}
- (BOOL)needsUpdateConstraints { return NO; }
- (BOOL)hasAmbiguousLayout { return NO; }
- (CGSize)systemLayoutSizeFittingSize:(CGSize)target { return [self systemLayoutSizeFittingSize:target withHorizontalFittingPriority:50 verticalFittingPriority:50]; }
- (CGSize)systemLayoutSizeFittingSize:(CGSize)target withHorizontalFittingPriority:(UILayoutPriority)hp verticalFittingPriority:(UILayoutPriority)vp
{
	extern CGSize MBFittingSize(UIView *view, CGSize target, UILayoutPriority hp, UILayoutPriority vp);
	return MBFittingSize(self, target, hp, vp);
}
@end

// =============================================================================================
// UIStackView
@implementation UIStackView {
	NSMutableArray *_arranged;
	UILayoutConstraintAxis _axis;
	UIStackViewDistribution _distribution;
	UIStackViewAlignment _alignment;
	CGFloat _spacing;
	BOOL _baseline, _marginsRelative;
	NSMapTable *_custom;
}
- (instancetype)initWithFrame:(CGRect)frame
{
	self = [super initWithFrame:frame];
	if (self) { _arranged = [NSMutableArray array]; _custom = [NSMapTable weakToStrongObjectsMapTable]; }
	return self;
}
- (instancetype)initWithArrangedSubviews:(NSArray *)views
{
	self = [self initWithFrame:CGRectZero];
	if (self) {
		[self setTranslatesAutoresizingMaskIntoConstraints:NO];
		for (UIView *v in views) [self addArrangedSubview:v];
	}
	return self;
}
- (NSArray *)arrangedSubviews { return [_arranged copy]; }
- (void)addArrangedSubview:(UIView *)v { [self insertArrangedSubview:v atIndex:[_arranged count]]; }
- (void)insertArrangedSubview:(UIView *)v atIndex:(NSUInteger)i
{
	if (v == nil) return;
	[_arranged removeObjectIdenticalTo:v];
	if (i > [_arranged count]) i = [_arranged count];
	[_arranged insertObject:v atIndex:i];
	[v setTranslatesAutoresizingMaskIntoConstraints:NO];
	if ([v superview] != self) [self addSubview:v];
	[self setNeedsLayout];
}
- (void)removeArrangedSubview:(UIView *)v { [_arranged removeObjectIdenticalTo:v]; [self setNeedsLayout]; }
- (void)willRemoveSubview:(NSView *)sub { [_arranged removeObjectIdenticalTo:sub]; [super willRemoveSubview:sub]; [self setNeedsLayout]; }
- (UILayoutConstraintAxis)axis { return _axis; }
- (void)setAxis:(UILayoutConstraintAxis)a { _axis = a; [self setNeedsLayout]; }
- (UIStackViewDistribution)distribution { return _distribution; }
- (void)setDistribution:(UIStackViewDistribution)d { _distribution = d; [self setNeedsLayout]; }
- (UIStackViewAlignment)alignment { return _alignment; }
- (void)setAlignment:(UIStackViewAlignment)a { _alignment = a; [self setNeedsLayout]; }
- (CGFloat)spacing { return _spacing; }
- (void)setSpacing:(CGFloat)s { _spacing = s; [self setNeedsLayout]; }
- (void)setCustomSpacing:(CGFloat)s afterView:(UIView *)v { [_custom setObject:@(s) forKey:v]; [self setNeedsLayout]; }
- (CGFloat)customSpacingAfterView:(UIView *)v { NSNumber *n = [_custom objectForKey:v]; return n ? [n doubleValue] : UIStackViewSpacingUseDefault; }
- (BOOL)isBaselineRelativeArrangement { return _baseline; }
- (void)setBaselineRelativeArrangement:(BOOL)v { _baseline = v; }
- (BOOL)isLayoutMarginsRelativeArrangement { return _marginsRelative; }
- (void)setLayoutMarginsRelativeArrangement:(BOOL)v { _marginsRelative = v; [self setNeedsLayout]; }
- (CGFloat)macbox_spacingAfter:(UIView *)v
{
	NSNumber *n = [_custom objectForKey:v];
	if (n && [n doubleValue] < 1e30) return [n doubleValue] == UIStackViewSpacingUseSystem ? 8 : [n doubleValue];
	return _spacing == UIStackViewSpacingUseSystem ? 8 : _spacing;
}
@end

// =============================================================================================
// The solve.
typedef struct MBEngine {
	MBSolver S;
	__unsafe_unretained NSMutableArray *items;   // views and guides with variables
	UIView *__unsafe_unretained root;
} MBEngine;

static double MBStrength(UILayoutPriority p) { return p >= 1000 ? 1e9 : pow(10.0, 8.0 * fmax(p, 1) / 1000.0); }

static int MBItemIndex(MBEngine *E, id item)
{
	NSUInteger i = [E->items indexOfObjectIdenticalTo:item];
	return i == NSNotFound ? -1 : (int)i;
}

static BOOL MBFree(id item, UIView *root)
{
	if ([item isKindOfClass:[UILayoutGuide class]]) return [(UILayoutGuide *)item macbox_kind] == 0;
	return item != root && ![item translatesAutoresizingMaskIntoConstraints];
}

// Adds the terms of item.attr * k to e. Returns NO if the item has no variables.
static BOOL MBTerms(MBEngine *E, MBExpr *e, id item, NSLayoutAttribute a, double k)
{
	int i = MBItemIndex(E, item);
	if (i < 0) return NO;
	int x = 4 * i, y = x + 1, w = x + 2, h = x + 3;
	UIEdgeInsets m = UIEdgeInsetsZero;
	if (a >= NSLayoutAttributeLeftMargin && [item isKindOfClass:[UIView class]]) m = [(UIView *)item layoutMargins];
	switch (a) {
	case NSLayoutAttributeLeft: case NSLayoutAttributeLeading: exprAdd(e, x, k); break;
	case NSLayoutAttributeRight: case NSLayoutAttributeTrailing: exprAdd(e, x, k); exprAdd(e, w, k); break;
	case NSLayoutAttributeTop: exprAdd(e, y, k); break;
	case NSLayoutAttributeBottom: exprAdd(e, y, k); exprAdd(e, h, k); break;
	case NSLayoutAttributeWidth: exprAdd(e, w, k); break;
	case NSLayoutAttributeHeight: exprAdd(e, h, k); break;
	case NSLayoutAttributeCenterX: exprAdd(e, x, k); exprAdd(e, w, k / 2); break;
	case NSLayoutAttributeCenterY: exprAdd(e, y, k); exprAdd(e, h, k / 2); break;
	case NSLayoutAttributeFirstBaseline:
		exprAdd(e, y, k);
		if ([item isKindOfClass:[UILabel class]]) e->constant += k * [MBNSFont([(UILabel *)item font]) ascender];
		else exprAdd(e, h, k);
		break;
	case NSLayoutAttributeLastBaseline:
		exprAdd(e, y, k); exprAdd(e, h, k);
		if ([item isKindOfClass:[UILabel class]]) e->constant += k * [MBNSFont([(UILabel *)item font]) descender];
		break;
	case NSLayoutAttributeLeftMargin: case NSLayoutAttributeLeadingMargin: exprAdd(e, x, k); e->constant += k * m.left; break;
	case NSLayoutAttributeRightMargin: case NSLayoutAttributeTrailingMargin: exprAdd(e, x, k); exprAdd(e, w, k); e->constant -= k * m.right; break;
	case NSLayoutAttributeTopMargin: exprAdd(e, y, k); e->constant += k * m.top; break;
	case NSLayoutAttributeBottomMargin: exprAdd(e, y, k); exprAdd(e, h, k); e->constant -= k * m.bottom; break;
	case NSLayoutAttributeCenterXWithinMargins: exprAdd(e, x, k); exprAdd(e, w, k / 2); e->constant += k * (m.left - m.right) / 2; break;
	case NSLayoutAttributeCenterYWithinMargins: exprAdd(e, y, k); exprAdd(e, h, k / 2); e->constant += k * (m.top - m.bottom) / 2; break;
	default: return NO;
	}
	return YES;
}

// item1.a1 rel item2.a2 * mult + c
static void MBAddRelation(MBEngine *E, id i1, NSLayoutAttribute a1, NSLayoutRelation rel, id i2, NSLayoutAttribute a2, double mult, double c, UILayoutPriority p, BOOL structural)
{
	MBExpr e; memset(&e, 0, sizeof e);
	if (!MBTerms(E, &e, i1, a1, 1)) return;
	if (i2 && a2 != NSLayoutAttributeNotAnAttribute) { if (!MBTerms(E, &e, i2, a2, -mult)) return; }
	e.constant -= c;
	solverAdd(&E->S, &e, rel == NSLayoutRelationEqual ? 0 : (rel < 0 ? -1 : 1), structural, MBStrength(p));
}

static void MBCollect(UIView *v, NSMutableArray *views)
{
	[views addObject:v];
	for (NSView *s in [v subviews]) if ([s isKindOfClass:[UIView class]]) MBCollect((UIView *)s, views);
}

static void MBAddItem(NSMutableArray *items, id item, UIView *root)
{
	if (item == nil || [items indexOfObjectIdenticalTo:item] != NSNotFound) return;
	if ([item isKindOfClass:[UILayoutGuide class]]) {
		UIView *o = [(UILayoutGuide *)item owningView];
		if (o) MBAddItem(items, o, root);
		[items addObject:item];
		return;
	}
	if (item != root) { UIView *p = MBSuperUIView(item); if (p) MBAddItem(items, p, root); }
	[items addObject:item];
}

// Frame origin of v relative to root, summing frames (scroll offsets ignored).
static NSPoint MBAbsOrigin(UIView *v, UIView *root)
{
	NSPoint p = NSZeroPoint;
	for (NSView *c = v; c != nil && c != root; c = [c superview]) { p.x += [c frame].origin.x; p.y += [c frame].origin.y; }
	return p;
}

static void MBStackConstraints(MBEngine *E, UIStackView *s)
{
	NSMutableArray *a = [NSMutableArray array];
	for (UIView *v in [s arrangedSubviews]) if (![v isHidden] && [v superview] == s && MBItemIndex(E, v) >= 0) [a addObject:v];
	BOOL H = [s axis] == UILayoutConstraintAxisHorizontal, M = [s isLayoutMarginsRelativeArrangement];
	NSLayoutAttribute L = H ? NSLayoutAttributeLeading : NSLayoutAttributeTop, T = H ? NSLayoutAttributeTrailing : NSLayoutAttributeBottom;
	NSLayoutAttribute SZ = H ? NSLayoutAttributeWidth : NSLayoutAttributeHeight;
	NSLayoutAttribute CL = H ? NSLayoutAttributeTop : NSLayoutAttributeLeading, CT = H ? NSLayoutAttributeBottom : NSLayoutAttributeTrailing;
	NSLayoutAttribute CC = H ? NSLayoutAttributeCenterY : NSLayoutAttributeCenterX, CS = H ? NSLayoutAttributeHeight : NSLayoutAttributeWidth;
	NSLayoutAttribute sL = M ? (H ? NSLayoutAttributeLeadingMargin : NSLayoutAttributeTopMargin) : L;
	NSLayoutAttribute sT = M ? (H ? NSLayoutAttributeTrailingMargin : NSLayoutAttributeBottomMargin) : T;
	NSLayoutAttribute sCL = M ? (H ? NSLayoutAttributeTopMargin : NSLayoutAttributeLeadingMargin) : CL;
	NSLayoutAttribute sCT = M ? (H ? NSLayoutAttributeBottomMargin : NSLayoutAttributeTrailingMargin) : CT;
	NSLayoutAttribute sCC = M ? (H ? NSLayoutAttributeCenterYWithinMargins : NSLayoutAttributeCenterXWithinMargins) : CC;
	NSUInteger n = [a count];
	if (n == 0) {
		if (MBFree(s, E->root)) {
			MBAddRelation(E, s, NSLayoutAttributeWidth, 0, nil, 0, 1, 0, 49, NO);
			MBAddRelation(E, s, NSLayoutAttributeHeight, 0, nil, 0, 1, 0, 49, NO);
		}
		return;
	}
	UIStackViewDistribution d = [s distribution];
	MBAddRelation(E, a[0], L, NSLayoutRelationEqual, s, sL, 1, 0, 1000, NO);
	MBAddRelation(E, a[n - 1], T, NSLayoutRelationEqual, s, sT, 1, 0, 1000, NO);
	for (NSUInteger i = 0; i + 1 < n; i++) {
		CGFloat sp = [s macbox_spacingAfter:a[i]];
		if (d == UIStackViewDistributionEqualSpacing || d == UIStackViewDistributionEqualCentering) {
			MBAddRelation(E, a[i + 1], L, NSLayoutRelationGreaterThanOrEqual, a[i], T, 1, sp, 1000, NO);
			if (i > 0) { // gap(i) == gap(0)
				MBExpr e; memset(&e, 0, sizeof e);
				MBTerms(E, &e, a[i + 1], L, 1); MBTerms(E, &e, a[i], T, -1);
				MBTerms(E, &e, a[1], L, -1); MBTerms(E, &e, a[0], T, 1);
				solverAdd(&E->S, &e, 0, NO, MBStrength(1000));
			}
		} else {
			MBAddRelation(E, a[i + 1], L, NSLayoutRelationEqual, a[i], T, 1, sp, 1000, NO);
		}
		if (d == UIStackViewDistributionFillEqually) MBAddRelation(E, a[i + 1], SZ, NSLayoutRelationEqual, a[0], SZ, 1, 0, 1000, NO);
		else if (d == UIStackViewDistributionFill || d == UIStackViewDistributionFillProportionally)
			{ CGSize ics = [a[i] intrinsicContentSize]; CGFloat iv = H ? ics.width : ics.height; // earlier views hug a little more: the last one stretches
			  if (iv >= 0) MBAddRelation(E, a[i], SZ, NSLayoutRelationLessThanOrEqual, nil, 0, 1, iv, 5, NO); }
	}
	UIStackViewAlignment al = [s alignment];
	for (UIView *v in a) {
		switch (al) {
		case UIStackViewAlignmentFill:
			MBAddRelation(E, v, CL, NSLayoutRelationEqual, s, sCL, 1, 0, 1000, NO);
			MBAddRelation(E, v, CT, NSLayoutRelationEqual, s, sCT, 1, 0, 1000, NO);
			break;
		case UIStackViewAlignmentCenter:
			MBAddRelation(E, v, CC, NSLayoutRelationEqual, s, sCC, 1, 0, 1000, NO);
			MBAddRelation(E, v, CL, NSLayoutRelationGreaterThanOrEqual, s, sCL, 1, 0, 1000, NO);
			MBAddRelation(E, v, CT, NSLayoutRelationLessThanOrEqual, s, sCT, 1, 0, 1000, NO);
			break;
		case UIStackViewAlignmentTrailing:
			MBAddRelation(E, v, CT, NSLayoutRelationEqual, s, sCT, 1, 0, 1000, NO);
			MBAddRelation(E, v, CL, NSLayoutRelationGreaterThanOrEqual, s, sCL, 1, 0, 1000, NO);
			break;
		default: // leading, top, baselines
			MBAddRelation(E, v, CL, NSLayoutRelationEqual, s, sCL, 1, 0, 1000, NO);
			MBAddRelation(E, v, CT, NSLayoutRelationLessThanOrEqual, s, sCT, 1, 0, 1000, NO);
			break;
		}
	}
	if (al != UIStackViewAlignmentFill && MBFree(s, E->root)) // the stack hugs its tallest (widest) view
		MBAddRelation(E, s, CS, NSLayoutRelationEqual, nil, 0, 1, 0, 49, NO);
}

// Builds the system for the tree under root and returns the participating items (or nil).
static NSMutableArray *MBBuild(MBEngine *E, UIView *root, NSMutableArray *views, NSMutableArray *constraints, NSMutableArray *stacks)
{
	NSMutableArray *items = [NSMutableArray array];
	for (UIView *v in views) {
		if (v != root && ![v translatesAutoresizingMaskIntoConstraints]) MBAddItem(items, v, root);
		MBViewState *s = MBStateIfAny(v);
		for (NSLayoutConstraint *c in (s ? s->constraints : nil)) {
			MBConstraintState *cs = MBCons(c);
			id i1 = cs->first, i2 = cs->second;
			UIView *v1 = MBItemView(i1), *v2 = MBItemView(i2);
			if (v1 == nil || (v1 != root && ![v1 isDescendantOf:root])) continue;
			if (i2 && (v2 == nil || (v2 != root && ![v2 isDescendantOf:root]))) continue;
			[constraints addObject:c];
			MBAddItem(items, i1, root);
			if (i2) MBAddItem(items, i2, root);
		}
		if ([v isKindOfClass:[UIStackView class]]) [stacks addObject:v];
	}
	return items;
}

static void MBPin(MBEngine *E, UIView *root, id item)
{
	int i = MBItemIndex(E, item);
	if ([item isKindOfClass:[UILayoutGuide class]]) {
		UILayoutGuide *g = item;
		int kind = g.macbox_kind;
		if (kind == 0) return;
		UIView *o = g.owningView;
		UIEdgeInsets in = kind == 1 ? [o safeAreaInsets] : [o layoutMargins];
		MBAddRelation(E, g, NSLayoutAttributeLeft, 0, o, NSLayoutAttributeLeft, 1, in.left, 1000, YES);
		MBAddRelation(E, g, NSLayoutAttributeTop, 0, o, NSLayoutAttributeTop, 1, in.top, 1000, YES);
		MBAddRelation(E, g, NSLayoutAttributeBottom, 0, o, NSLayoutAttributeBottom, 1, -in.bottom, 1000, YES);
		if (kind == 3) { // readable width: at most 672 pt, centred within the margins
			MBAddRelation(E, g, NSLayoutAttributeWidth, NSLayoutRelationLessThanOrEqual, nil, 0, 1, 672, 1000, YES);
			MBAddRelation(E, g, NSLayoutAttributeCenterX, 0, o, NSLayoutAttributeCenterXWithinMargins, 1, 0, 1000, YES);
			MBAddRelation(E, g, NSLayoutAttributeWidth, 0, o, NSLayoutAttributeWidth, 1, -in.left - in.right, 999, NO);
		} else MBAddRelation(E, g, NSLayoutAttributeRight, 0, o, NSLayoutAttributeRight, 1, -in.right, 1000, YES);
		return;
	}
	UIView *v = item;
	NSRect f = [v frame];
	MBExpr e;
	if (v == root) {
		NSRect b = [v bounds];
		memset(&e, 0, sizeof e); exprAdd(&e, 4 * i, 1); solverAdd(&E->S, &e, 0, 1, 0);
		memset(&e, 0, sizeof e); exprAdd(&e, 4 * i + 1, 1); solverAdd(&E->S, &e, 0, 1, 0);
		memset(&e, 0, sizeof e); exprAdd(&e, 4 * i + 2, 1); e.constant = -b.size.width; solverAdd(&E->S, &e, 0, 1, 0);
		memset(&e, 0, sizeof e); exprAdd(&e, 4 * i + 3, 1); e.constant = -b.size.height; solverAdd(&E->S, &e, 0, 1, 0);
		return;
	}
	UIView *p = MBSuperUIView(v);
	int pi = p ? MBItemIndex(E, p) : -1;
	NSPoint abs = MBAbsOrigin(v, root);
	for (int k = 0; k < 2; k++) {
		memset(&e, 0, sizeof e);
		exprAdd(&e, 4 * i + k, 1);
		if (pi >= 0) { exprAdd(&e, 4 * pi + k, -1); e.constant = -(k ? f.origin.y : f.origin.x); }
		else e.constant = -(k ? abs.y : abs.x);
		solverAdd(&E->S, &e, 0, 1, 0);
	}
	memset(&e, 0, sizeof e); exprAdd(&e, 4 * i + 2, 1); e.constant = -f.size.width; solverAdd(&E->S, &e, 0, 1, 0);
	memset(&e, 0, sizeof e); exprAdd(&e, 4 * i + 3, 1); e.constant = -f.size.height; solverAdd(&E->S, &e, 0, 1, 0);
}

static void MBIntrinsic(MBEngine *E, UIView *v)
{
	CGSize s = [v intrinsicContentSize];
	MBViewState *st = MBStateIfAny(v);
	// fixed-size controls hug at 750 in UIKit (a switch never stretches next to its label)
	float fixedHug = ([v isKindOfClass:[UISwitch class]] || [v isKindOfClass:[UIStepper class]] || [v isKindOfClass:[UIActivityIndicatorView class]]) ? 750 : 250;
	float hug0 = st && st->hugSet[0] ? st->hug[0] : fixedHug, hug1 = st && st->hugSet[1] ? st->hug[1] : fixedHug;
	float cr0 = st && st->crSet[0] ? st->cr[0] : 750, cr1 = st && st->crSet[1] ? st->cr[1] : 750;
	if (s.width >= 0) {
		MBAddRelation(E, v, NSLayoutAttributeWidth, NSLayoutRelationGreaterThanOrEqual, nil, 0, 1, s.width, cr0, NO);
		MBAddRelation(E, v, NSLayoutAttributeWidth, NSLayoutRelationLessThanOrEqual, nil, 0, 1, s.width, hug0, NO);
	}
	if (s.height >= 0) {
		MBAddRelation(E, v, NSLayoutAttributeHeight, NSLayoutRelationGreaterThanOrEqual, nil, 0, 1, s.height, cr1, NO);
		MBAddRelation(E, v, NSLayoutAttributeHeight, NSLayoutRelationLessThanOrEqual, nil, 0, 1, s.height, hug1, NO);
	}
}

static void MBEngineInit(MBEngine *E, int nitems, int nrows)
{
	memset(&E->S, 0, sizeof E->S);
	int cap = 4 * nitems + 3 * nrows + 16;
	E->S.cap = cap;
	E->S.type = calloc(cap, 1);
	E->S.basic = calloc(cap, sizeof(MBRow *));
	E->S.list = calloc(cap, sizeof(int));
	E->S.objective.c = calloc(cap, sizeof(double));
	for (int i = 0; i < 4 * nitems; i++) symNew(&E->S, SYM_EXT);
}
static void MBEngineFree(MBEngine *E)
{
	for (int i = 0; i < E->S.nlist; i++) rowFree(E->S.basic[E->S.list[i]]);
	free(E->S.type); free(E->S.basic); free(E->S.list); free(E->S.objective.c);
}

// Number of rows a build can add (upper bound used to size the tableau).
static int MBRowBound(NSArray *items, NSArray *constraints, NSArray *stacks)
{
	int n = 4 * (int)[items count] + 4 * (int)[items count] + (int)[constraints count];
	for (UIStackView *s in stacks) n += 8 * (int)[[s arrangedSubviews] count] + 4;
	return n + 8;
}

static void MBSolveInto(MBEngine *E, UIView *root, NSArray *items, NSArray *constraints, NSArray *stacks, BOOL apply, CGSize *rootFit)
{
	for (id it in items) if (!MBFree(it, root) || it == root) MBPin(E, root, it);
	for (id it in items) if ([it isKindOfClass:[UIView class]] && MBFree(it, root)) MBIntrinsic(E, it);
	for (UIStackView *s in stacks) if (MBItemIndex(E, s) >= 0) MBStackConstraints(E, s);
	for (NSLayoutConstraint *c in constraints) {
		MBConstraintState *cs = MBCons(c);
		MBAddRelation(E, cs->first, cs->a1, cs->rel, cs->second, cs->a2, cs->mult, cs->constant, cs->priority, NO);
	}
	if (E->S.failed) { fprintf(stderr, "[macbox-uikit] layout: solver failed (%d)\n", E->S.failed); return; }
	if (!apply) return;
	BOOL trace = MacboxUIKitTrace("layout");
	for (NSUInteger i = 0; i < [items count]; i++) {
		id it = items[i];
		double x = round(solverValue(&E->S, 4 * (int)i)), y = round(solverValue(&E->S, 4 * (int)i + 1));
		double w = round(solverValue(&E->S, 4 * (int)i + 2)), h = round(solverValue(&E->S, 4 * (int)i + 3));
		if ([it isKindOfClass:[UILayoutGuide class]]) {
			UIView *o = [(UILayoutGuide *)it owningView];
			int oi = MBItemIndex(E, o);
			double ox = oi >= 0 ? round(solverValue(&E->S, 4 * oi)) : 0, oy = oi >= 0 ? round(solverValue(&E->S, 4 * oi + 1)) : 0;
			[(UILayoutGuide *)it setMacbox_frame:CGRectMake(x - ox, y - oy, fmax(0, w), fmax(0, h))];
			continue;
		}
		if (!MBFree(it, root)) continue;
		UIView *p = MBSuperUIView(it);
		int pi = p ? MBItemIndex(E, p) : -1;
		double px = pi >= 0 ? round(solverValue(&E->S, 4 * pi)) : MBAbsOrigin(p, root).x;
		double py = pi >= 0 ? round(solverValue(&E->S, 4 * pi + 1)) : MBAbsOrigin(p, root).y;
		NSRect f = NSMakeRect(x - px, y - py, fmax(0, w), fmax(0, h));
		if (trace) fprintf(stderr, "[uikit-layout] %s %p frame %.0f %.0f %.0f %.0f\n", object_getClassName(it), it, f.origin.x, f.origin.y, f.size.width, f.size.height);
		if (!NSEqualRects(f, [it frame])) { [(UIView *)it setFrame:f]; [MBSuperUIView(it) setNeedsLayout]; }
	}
}

void MacboxUIKitSolveConstraints(UIView *root)
{
	if (root == nil) return;
	NSMutableArray *views = [NSMutableArray array], *constraints = [NSMutableArray array], *stacks = [NSMutableArray array];
	MBCollect(root, views);
	MBEngine E;
	NSMutableArray *items = MBBuild(&E, root, views, constraints, stacks);
	if ([items count] == 0) return;
	if ([items indexOfObjectIdenticalTo:root] == NSNotFound) [items insertObject:root atIndex:0];
	// guides of participating views are items too (their rows are cheap)
	E.items = items;
	E.root = root;
	MBEngineInit(&E, (int)[items count], MBRowBound(items, constraints, stacks));
	MBSolveInto(&E, root, items, constraints, stacks, YES, NULL);
	MBEngineFree(&E);
}

// systemLayoutSizeFittingSize: solve the subtree under view with view free and its size pulled
// towards target at the fitting priorities.
CGSize MBFittingSize(UIView *view, CGSize target, UILayoutPriority hp, UILayoutPriority vp)
{
	NSMutableArray *views = [NSMutableArray array], *constraints = [NSMutableArray array], *stacks = [NSMutableArray array];
	MBCollect(view, views);
	MBEngine E;
	UIView *fakeRoot = view; // pin the origin only
	NSMutableArray *items = MBBuild(&E, fakeRoot, views, constraints, stacks);
	if ([items count] == 0) { CGSize s = [view intrinsicContentSize]; return CGSizeMake(s.width < 0 ? target.width : s.width, s.height < 0 ? target.height : s.height); }
	if ([items indexOfObjectIdenticalTo:view] == NSNotFound) [items insertObject:view atIndex:0];
	E.items = items; E.root = nil;
	MBEngineInit(&E, (int)[items count], MBRowBound(items, constraints, stacks) + 8);
	int i = MBItemIndex(&E, view);
	MBExpr e;
	memset(&e, 0, sizeof e); exprAdd(&e, 4 * i, 1); solverAdd(&E.S, &e, 0, 1, 0);
	memset(&e, 0, sizeof e); exprAdd(&e, 4 * i + 1, 1); solverAdd(&E.S, &e, 0, 1, 0);
	memset(&e, 0, sizeof e); exprAdd(&e, 4 * i + 2, 1); e.constant = -target.width; solverAdd(&E.S, &e, 0, hp >= 1000, MBStrength(hp));
	memset(&e, 0, sizeof e); exprAdd(&e, 4 * i + 3, 1); e.constant = -target.height; solverAdd(&E.S, &e, 0, vp >= 1000, MBStrength(vp));
	for (id it in items) if (it != view && !MBFree(it, nil)) MBPin(&E, view, it);
	for (id it in items) if (it != view && [it isKindOfClass:[UIView class]] && MBFree(it, nil)) MBIntrinsic(&E, it);
	for (UIStackView *s in stacks) if (MBItemIndex(&E, s) >= 0) MBStackConstraints(&E, s);
	for (NSLayoutConstraint *c in constraints) {
		MBConstraintState *cs = MBCons(c);
		MBAddRelation(&E, cs->first, cs->a1, cs->rel, cs->second, cs->a2, cs->mult, cs->constant, cs->priority, NO);
	}
	CGSize out = CGSizeMake(ceil(solverValue(&E.S, 4 * i + 2)), ceil(solverValue(&E.S, 4 * i + 3)));
	MBEngineFree(&E);
	return out;
}
