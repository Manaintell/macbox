// MacboxUIKitCollection.m - compiled INTO UIKit.framework by runtime/uikit/build-uikit.sh.
//
// UICollectionView and its layouts (see ext/include/UIKit/UICollectionView.h). Clean-room, from
// Apple's public UIKit documentation. The collection view is the extension's UIScrollView; it asks
// its layout for the attributes of the elements in the visible bounds on every scroll and keeps
// exactly those elements as subviews, reusing the others through per-identifier queues.
// MACBOX_UIKIT_TRACE=collection prints dequeues, selection and layout passes.
#import "MacboxUIKitInternal.h"
#import <UIKit/UICollectionView.h>
#import <UIKit/UINib.h>
#import <UIKit/UIImageView.h>
#include <float.h>

static BOOL MBCT(void) { return MacboxUIKitTrace("collection"); }

NSString *const UICollectionElementKindSectionHeader = @"UICollectionElementKindSectionHeader";
NSString *const UICollectionElementKindSectionFooter = @"UICollectionElementKindSectionFooter";
const CGSize UICollectionViewFlowLayoutAutomaticSize = {DBL_MAX, DBL_MAX};
const NSDirectionalEdgeInsets NSDirectionalEdgeInsetsZero = {0, 0, 0, 0};

static NSNumber *MBCKey(NSInteger s, NSInteger i) { return @(((long long)s << 32) | (long long)(i & 0xffffffff)); }
static NSNumber *MBCKeyOf(NSIndexPath *p) { return MBCKey([p section], [p item]); }
static NSIndexPath *MBCPath(NSNumber *k) { long long v = [k longLongValue]; return [NSIndexPath indexPathForItem:(NSInteger)(int)(v & 0xffffffff) inSection:(NSInteger)(v >> 32)]; }
static NSString *MBSuppKey(NSString *kind, NSIndexPath *p) { return [NSString stringWithFormat:@"%@|%ld|%ld", kind, (long)[p section], (long)[p item]]; }

// =============================================================================================
@implementation UICollectionViewLayoutAttributes {
	CGRect _frame;
	CGAffineTransform _transform;
	CGFloat _alpha;
	NSInteger _z;
	BOOL _hidden;
	NSIndexPath *_ip;
	UICollectionElementCategory _cat;
	NSString *_kind;
}
- (instancetype)init { self = [super init]; if (self) { _alpha = 1; _transform = CGAffineTransformIdentity; } return self; }
+ (instancetype)layoutAttributesForCellWithIndexPath:(NSIndexPath *)p
{
	UICollectionViewLayoutAttributes *a = [self new]; a->_ip = p; a->_cat = UICollectionElementCategoryCell; return a;
}
+ (instancetype)layoutAttributesForSupplementaryViewOfKind:(NSString *)kind withIndexPath:(NSIndexPath *)p
{
	UICollectionViewLayoutAttributes *a = [self new]; a->_ip = p; a->_cat = UICollectionElementCategorySupplementaryView; a->_kind = [kind copy]; return a;
}
+ (instancetype)layoutAttributesForDecorationViewOfKind:(NSString *)kind withIndexPath:(NSIndexPath *)p
{
	UICollectionViewLayoutAttributes *a = [self new]; a->_ip = p; a->_cat = UICollectionElementCategoryDecorationView; a->_kind = [kind copy]; return a;
}
- (id)copyWithZone:(NSZone *)z
{
	UICollectionViewLayoutAttributes *a = [[[self class] alloc] init];
	a->_frame = _frame; a->_transform = _transform; a->_alpha = _alpha; a->_z = _z; a->_hidden = _hidden;
	a->_ip = _ip; a->_cat = _cat; a->_kind = _kind;
	return a;
}
- (CGRect)frame { return _frame; }
- (void)setFrame:(CGRect)f { _frame = f; }
- (CGPoint)center { return CGPointMake(CGRectGetMidX(_frame), CGRectGetMidY(_frame)); }
- (void)setCenter:(CGPoint)c { _frame.origin = CGPointMake(c.x - _frame.size.width / 2, c.y - _frame.size.height / 2); }
- (CGSize)size { return _frame.size; }
- (void)setSize:(CGSize)s { CGPoint c = [self center]; _frame.size = s; [self setCenter:c]; }
- (CGRect)bounds { return CGRectMake(0, 0, _frame.size.width, _frame.size.height); }
- (void)setBounds:(CGRect)b { [self setSize:b.size]; }
- (CGAffineTransform)transform { return _transform; }
- (void)setTransform:(CGAffineTransform)t { _transform = t; }
- (CGFloat)alpha { return _alpha; }
- (void)setAlpha:(CGFloat)a { _alpha = a; }
- (NSInteger)zIndex { return _z; }
- (void)setZIndex:(NSInteger)z { _z = z; }
- (BOOL)isHidden { return _hidden; }
- (void)setHidden:(BOOL)h { _hidden = h; }
- (NSIndexPath *)indexPath { return _ip; }
- (void)setIndexPath:(NSIndexPath *)p { _ip = p; }
- (UICollectionElementCategory)representedElementCategory { return _cat; }
- (NSString *)representedElementKind { return _kind; }
- (NSString *)description
{
	return [NSString stringWithFormat:@"<%s %ld-%ld %@ frame %@>", object_getClassName(self), (long)[_ip section], (long)[_ip item],
	        _kind ?: @"cell", NSStringFromCGRect(_frame)];
}
@end

// =============================================================================================
@interface UICollectionView (MacboxLayoutHooks)
- (void)macbox_layoutInvalidated;
@end

@implementation UICollectionViewLayout {
	__weak UICollectionView *_cv;
}
- (UICollectionView *)collectionView { return _cv; }
- (void)macbox_setCollectionView:(UICollectionView *)cv { _cv = cv; }
+ (Class)layoutAttributesClass { return [UICollectionViewLayoutAttributes class]; }
- (void)prepareLayout {}
- (CGSize)collectionViewContentSize { return CGSizeZero; }
- (NSArray *)layoutAttributesForElementsInRect:(CGRect)rect { return nil; }
- (UICollectionViewLayoutAttributes *)layoutAttributesForItemAtIndexPath:(NSIndexPath *)p { return nil; }
- (UICollectionViewLayoutAttributes *)layoutAttributesForSupplementaryViewOfKind:(NSString *)k atIndexPath:(NSIndexPath *)p { return nil; }
- (BOOL)shouldInvalidateLayoutForBoundsChange:(CGRect)b { return NO; }
- (void)invalidateLayout { [_cv macbox_layoutInvalidated]; }
- (CGPoint)targetContentOffsetForProposedContentOffset:(CGPoint)p { return p; }
- (CGPoint)targetContentOffsetForProposedContentOffset:(CGPoint)p withScrollingVelocity:(CGPoint)v { return p; }
@end

// A layout that computed all its attributes in -prepareLayout (flow and compositional).
@interface MBPreparedLayoutStore : NSObject {
@public
	NSMutableArray *all;
	NSMutableDictionary *cells, *supps;
	CGSize content, preparedFor;
}
@end
@implementation MBPreparedLayoutStore
- (instancetype)init { self = [super init]; if (self) { all = [NSMutableArray array]; cells = [NSMutableDictionary dictionary]; supps = [NSMutableDictionary dictionary]; } return self; }
- (void)reset { [all removeAllObjects]; [cells removeAllObjects]; [supps removeAllObjects]; content = CGSizeZero; }
- (void)add:(UICollectionViewLayoutAttributes *)a
{
	[all addObject:a];
	if ([a representedElementCategory] == UICollectionElementCategoryCell) cells[MBCKeyOf([a indexPath])] = a;
	else supps[MBSuppKey([a representedElementKind], [a indexPath])] = a;
}
- (NSArray *)inRect:(CGRect)r
{
	NSMutableArray *o = [NSMutableArray array];
	for (UICollectionViewLayoutAttributes *a in all) if (CGRectIntersectsRect([a frame], r)) [o addObject:a];
	return o;
}
@end

// =============================================================================================
@implementation UICollectionViewFlowLayout {
	CGFloat _line, _inter;
	CGSize _item, _est, _header, _footer;
	UICollectionViewScrollDirection _dir;
	UIEdgeInsets _inset;
	BOOL _pinH, _pinF;
	MBPreparedLayoutStore *_st;
}
- (instancetype)init
{
	self = [super init];
	if (self) { _line = 10; _inter = 10; _item = CGSizeMake(50, 50); _st = [MBPreparedLayoutStore new]; }
	return self;
}
- (CGFloat)minimumLineSpacing { return _line; }
- (void)setMinimumLineSpacing:(CGFloat)v { _line = v; [self invalidateLayout]; }
- (CGFloat)minimumInteritemSpacing { return _inter; }
- (void)setMinimumInteritemSpacing:(CGFloat)v { _inter = v; [self invalidateLayout]; }
- (CGSize)itemSize { return _item; }
- (void)setItemSize:(CGSize)s { _item = s; [self invalidateLayout]; }
- (CGSize)estimatedItemSize { return _est; }
- (void)setEstimatedItemSize:(CGSize)s { _est = s; [self invalidateLayout]; }
- (UICollectionViewScrollDirection)scrollDirection { return _dir; }
- (void)setScrollDirection:(UICollectionViewScrollDirection)d { _dir = d; [self invalidateLayout]; }
- (CGSize)headerReferenceSize { return _header; }
- (void)setHeaderReferenceSize:(CGSize)s { _header = s; [self invalidateLayout]; }
- (CGSize)footerReferenceSize { return _footer; }
- (void)setFooterReferenceSize:(CGSize)s { _footer = s; [self invalidateLayout]; }
- (UIEdgeInsets)sectionInset { return _inset; }
- (void)setSectionInset:(UIEdgeInsets)i { _inset = i; [self invalidateLayout]; }
- (BOOL)sectionHeadersPinToVisibleBounds { return _pinH; }
- (void)setSectionHeadersPinToVisibleBounds:(BOOL)v { _pinH = v; }
- (BOOL)sectionFootersPinToVisibleBounds { return _pinF; }
- (void)setSectionFootersPinToVisibleBounds:(BOOL)v { _pinF = v; }

- (void)prepareLayout
{
	[super prepareLayout];
	[_st reset];
	UICollectionView *cv = [self collectionView];
	if (cv == nil) return;
	id d = [cv delegate];
	BOOL vertical = _dir == UICollectionViewScrollDirectionVertical;
	CGSize B = [cv bounds].size;
	_st->preparedFor = B;
	// "main" runs along the scroll direction, "cross" across it (lines are filled along cross)
	CGFloat crossTotal = vertical ? B.width : B.height;
	CGFloat pos = 0;
	NSInteger nsec = [cv numberOfSections];
	for (NSInteger s = 0; s < nsec; s++) {
		UIEdgeInsets in = [d respondsToSelector:@selector(collectionView:layout:insetForSectionAtIndex:)] ? [d collectionView:cv layout:self insetForSectionAtIndex:s] : _inset;
		CGFloat lineSp = [d respondsToSelector:@selector(collectionView:layout:minimumLineSpacingForSectionAtIndex:)] ? [d collectionView:cv layout:self minimumLineSpacingForSectionAtIndex:s] : _line;
		CGFloat interSp = [d respondsToSelector:@selector(collectionView:layout:minimumInteritemSpacingForSectionAtIndex:)] ? [d collectionView:cv layout:self minimumInteritemSpacingForSectionAtIndex:s] : _inter;
		CGSize hs = [d respondsToSelector:@selector(collectionView:layout:referenceSizeForHeaderInSection:)] ? [d collectionView:cv layout:self referenceSizeForHeaderInSection:s] : _header;
		CGSize fs = [d respondsToSelector:@selector(collectionView:layout:referenceSizeForFooterInSection:)] ? [d collectionView:cv layout:self referenceSizeForFooterInSection:s] : _footer;
		CGFloat hMain = vertical ? hs.height : hs.width, fMain = vertical ? fs.height : fs.width;
		NSIndexPath *sp = [NSIndexPath indexPathForItem:0 inSection:s];
		if (hMain > 0) {
			UICollectionViewLayoutAttributes *a = [[[self class] layoutAttributesClass] layoutAttributesForSupplementaryViewOfKind:UICollectionElementKindSectionHeader withIndexPath:sp];
			a.frame = vertical ? CGRectMake(0, pos, B.width, hMain) : CGRectMake(pos, 0, hMain, B.height);
			[_st add:a];
			pos += hMain;
		}
		CGFloat inMainStart = vertical ? in.top : in.left, inMainEnd = vertical ? in.bottom : in.right;
		CGFloat inCrossStart = vertical ? in.left : in.top, inCrossEnd = vertical ? in.right : in.bottom;
		CGFloat avail = fmax(0, crossTotal - inCrossStart - inCrossEnd);
		pos += inMainStart;
		NSInteger n = [cv numberOfItemsInSection:s];
		NSMutableArray *line = [NSMutableArray array]; // NSValue sizes, then attrs
		NSMutableArray *lineAttrs = [NSMutableArray array];
		__block CGFloat lineCross = 0, lineMain = 0;
		BOOL firstLine = YES;
		void (^flush)(void) = ^{};
		CGFloat *posp = &pos;
		flush = ^{
			NSUInteger k = [lineAttrs count];
			if (k == 0) return;
			CGFloat sum = 0;
			for (UICollectionViewLayoutAttributes *a in lineAttrs) sum += vertical ? a.size.width : a.size.height;
			CGFloat gap = k > 1 ? (avail - sum) / (k - 1) : 0, c = inCrossStart + (k == 1 ? (avail - sum) / 2 : 0);
			if (k > 1 && gap < interSp) gap = interSp;
			for (UICollectionViewLayoutAttributes *a in lineAttrs) {
				CGSize z = a.size;
				CGFloat zMain = vertical ? z.height : z.width, zCross = vertical ? z.width : z.height;
				CGFloat m = *posp + floor((lineMain - zMain) / 2);
				a.frame = vertical ? CGRectMake(floor(c), m, z.width, z.height) : CGRectMake(m, floor(c), z.width, z.height);
				c += zCross + gap;
			}
			*posp += lineMain;
			[lineAttrs removeAllObjects];
			lineCross = 0; lineMain = 0;
		};
		for (NSInteger i = 0; i < n; i++) {
			NSIndexPath *p = [NSIndexPath indexPathForItem:i inSection:s];
			CGSize z = [d respondsToSelector:@selector(collectionView:layout:sizeForItemAtIndexPath:)] ? [d collectionView:cv layout:self sizeForItemAtIndexPath:p]
			         : (_est.width > 0 && _est.height > 0 && _est.width < 1e6 ? _est : _item);
			CGFloat zCross = fmin(vertical ? z.width : z.height, avail), zMain = vertical ? z.height : z.width;
			z = vertical ? CGSizeMake(zCross, zMain) : CGSizeMake(zMain, zCross);
			if ([lineAttrs count] > 0 && lineCross + interSp + zCross > avail + 0.001) {
				flush();
				pos += lineSp;
			}
			if (firstLine) firstLine = NO;
			UICollectionViewLayoutAttributes *a = [[[self class] layoutAttributesClass] layoutAttributesForCellWithIndexPath:p];
			a.frame = CGRectMake(0, 0, z.width, z.height);
			[lineAttrs addObject:a];
			[_st add:a];
			lineCross += ([lineAttrs count] > 1 ? interSp : 0) + zCross;
			lineMain = fmax(lineMain, zMain);
		}
		flush();
		(void)line;
		pos += inMainEnd;
		if (fMain > 0) {
			UICollectionViewLayoutAttributes *a = [[[self class] layoutAttributesClass] layoutAttributesForSupplementaryViewOfKind:UICollectionElementKindSectionFooter withIndexPath:sp];
			a.frame = vertical ? CGRectMake(0, pos, B.width, fMain) : CGRectMake(pos, 0, fMain, B.height);
			[_st add:a];
			pos += fMain;
		}
	}
	_st->content = vertical ? CGSizeMake(B.width, pos) : CGSizeMake(pos, B.height);
	if (MBCT()) fprintf(stderr, "[uikit-collection] flow layout: %lu elements, content %.0fx%.0f\n", (unsigned long)[_st->all count], _st->content.width, _st->content.height);
}
- (CGSize)collectionViewContentSize { return _st->content; }
- (NSArray *)layoutAttributesForElementsInRect:(CGRect)r { return [_st inRect:r]; }
- (UICollectionViewLayoutAttributes *)layoutAttributesForItemAtIndexPath:(NSIndexPath *)p { return _st->cells[MBCKeyOf(p)]; }
- (UICollectionViewLayoutAttributes *)layoutAttributesForSupplementaryViewOfKind:(NSString *)k atIndexPath:(NSIndexPath *)p { return _st->supps[MBSuppKey(k, p)]; }
- (BOOL)shouldInvalidateLayoutForBoundsChange:(CGRect)b { return !CGSizeEqualToSize(b.size, _st->preparedFor); }
@end

// =============================================================================================
// Compositional layout
@implementation NSCollectionLayoutItem {
@protected
	NSCollectionLayoutSize *_size;
	NSDirectionalEdgeInsets _insets;
	NSCollectionLayoutEdgeSpacing *_edge;
	NSArray *_supp;
}
+ (instancetype)itemWithLayoutSize:(NSCollectionLayoutSize *)s { NSCollectionLayoutItem *i = [self new]; i->_size = s; return i; }
+ (instancetype)itemWithLayoutSize:(NSCollectionLayoutSize *)s supplementaryItems:(NSArray *)supp { NSCollectionLayoutItem *i = [self itemWithLayoutSize:s]; i->_supp = [supp copy]; return i; }
- (id)copyWithZone:(NSZone *)z { return self; }
- (NSDirectionalEdgeInsets)contentInsets { return _insets; }
- (void)setContentInsets:(NSDirectionalEdgeInsets)i { _insets = i; }
- (NSCollectionLayoutEdgeSpacing *)edgeSpacing { return _edge; }
- (void)setEdgeSpacing:(NSCollectionLayoutEdgeSpacing *)e { _edge = e; }
- (NSCollectionLayoutSize *)layoutSize { return _size; }
@end

@implementation NSCollectionLayoutGroup {
	NSArray *_subitems;
	NSInteger _count;       // > 0: one subitem repeated count times, sized to divide the group
	BOOL _vertical;
	NSCollectionLayoutSpacing *_spacing;
}
+ (instancetype)macbox:(NSCollectionLayoutSize *)s items:(NSArray *)items count:(NSInteger)count vertical:(BOOL)v
{
	NSCollectionLayoutGroup *g = [self itemWithLayoutSize:s];
	g->_subitems = [items copy]; g->_count = count; g->_vertical = v;
	return g;
}
+ (instancetype)horizontalGroupWithLayoutSize:(NSCollectionLayoutSize *)s subitem:(NSCollectionLayoutItem *)i count:(NSInteger)c { return [self macbox:s items:@[i] count:MAX(c, 1) vertical:NO]; }
+ (instancetype)horizontalGroupWithLayoutSize:(NSCollectionLayoutSize *)s repeatingSubitem:(NSCollectionLayoutItem *)i count:(NSInteger)c { return [self macbox:s items:@[i] count:MAX(c, 1) vertical:NO]; }
+ (instancetype)horizontalGroupWithLayoutSize:(NSCollectionLayoutSize *)s subitems:(NSArray *)items { return [self macbox:s items:items count:0 vertical:NO]; }
+ (instancetype)verticalGroupWithLayoutSize:(NSCollectionLayoutSize *)s subitem:(NSCollectionLayoutItem *)i count:(NSInteger)c { return [self macbox:s items:@[i] count:MAX(c, 1) vertical:YES]; }
+ (instancetype)verticalGroupWithLayoutSize:(NSCollectionLayoutSize *)s repeatingSubitem:(NSCollectionLayoutItem *)i count:(NSInteger)c { return [self macbox:s items:@[i] count:MAX(c, 1) vertical:YES]; }
+ (instancetype)verticalGroupWithLayoutSize:(NSCollectionLayoutSize *)s subitems:(NSArray *)items { return [self macbox:s items:items count:0 vertical:YES]; }
- (NSCollectionLayoutSpacing *)interItemSpacing { return _spacing; }
- (void)setInterItemSpacing:(NSCollectionLayoutSpacing *)s { _spacing = s; }
- (NSArray *)subitems { return _subitems; }
- (NSInteger)macbox_count { return _count; }
- (BOOL)macbox_vertical { return _vertical; }
@end

@implementation NSCollectionLayoutBoundarySupplementaryItem {
	NSString *_kind;
	NSRectAlignment _align;
	BOOL _pin, _extends;
}
+ (instancetype)boundarySupplementaryItemWithLayoutSize:(NSCollectionLayoutSize *)s elementKind:(NSString *)k alignment:(NSRectAlignment)a
{
	NSCollectionLayoutBoundarySupplementaryItem *b = [self itemWithLayoutSize:s];
	b->_kind = [k copy]; b->_align = a; b->_extends = YES;
	return b;
}
- (NSString *)elementKind { return _kind; }
- (NSRectAlignment)alignment { return _align; }
- (BOOL)pinToVisibleBounds { return _pin; }
- (void)setPinToVisibleBounds:(BOOL)v { _pin = v; }
- (BOOL)extendsBoundary { return _extends; }
- (void)setExtendsBoundary:(BOOL)v { _extends = v; }
@end

@implementation NSCollectionLayoutSection {
	NSCollectionLayoutGroup *_group;
	NSDirectionalEdgeInsets _insets;
	CGFloat _spacing;
	UICollectionLayoutSectionOrthogonalScrollingBehavior _ortho;
	NSArray *_boundary;
}
+ (instancetype)sectionWithGroup:(NSCollectionLayoutGroup *)g { NSCollectionLayoutSection *s = [self new]; s->_group = g; s->_boundary = @[]; return s; }
- (id)copyWithZone:(NSZone *)z { return self; }
- (NSCollectionLayoutGroup *)group { return _group; }
- (NSDirectionalEdgeInsets)contentInsets { return _insets; }
- (void)setContentInsets:(NSDirectionalEdgeInsets)i { _insets = i; }
- (CGFloat)interGroupSpacing { return _spacing; }
- (void)setInterGroupSpacing:(CGFloat)s { _spacing = s; }
- (UICollectionLayoutSectionOrthogonalScrollingBehavior)orthogonalScrollingBehavior { return _ortho; }
- (void)setOrthogonalScrollingBehavior:(UICollectionLayoutSectionOrthogonalScrollingBehavior)b { _ortho = b; }
- (NSArray *)boundarySupplementaryItems { return _boundary; }
- (void)setBoundarySupplementaryItems:(NSArray *)a { _boundary = [a copy] ?: @[]; }
@end

@implementation UICollectionViewCompositionalLayoutConfiguration {
	UICollectionViewScrollDirection _dir;
	CGFloat _spacing;
	NSArray *_boundary;
}
- (id)copyWithZone:(NSZone *)z
{
	UICollectionViewCompositionalLayoutConfiguration *c = [[self class] new];
	c->_dir = _dir; c->_spacing = _spacing; c->_boundary = _boundary;
	return c;
}
- (UICollectionViewScrollDirection)scrollDirection { return _dir; }
- (void)setScrollDirection:(UICollectionViewScrollDirection)d { _dir = d; }
- (CGFloat)interSectionSpacing { return _spacing; }
- (void)setInterSectionSpacing:(CGFloat)s { _spacing = s; }
- (NSArray *)boundarySupplementaryItems { return _boundary ?: @[]; }
- (void)setBoundarySupplementaryItems:(NSArray *)a { _boundary = [a copy]; }
@end

@interface MBLayoutContainer : NSObject
@property (nonatomic) CGSize contentSize;
@property (nonatomic) CGSize effectiveContentSize;
@property (nonatomic) NSDirectionalEdgeInsets contentInsets;
@property (nonatomic) NSDirectionalEdgeInsets effectiveContentInsets;
@end
@implementation MBLayoutContainer
@end
@interface MBLayoutEnvironment : NSObject <NSCollectionLayoutEnvironment>
@property (nonatomic, strong) MBLayoutContainer *container;
@end
@implementation MBLayoutEnvironment
- (id)traitCollection { return nil; }
@end

static CGFloat MBDim(NSCollectionLayoutDimension *d, CGSize container)
{
	if ([d isFractionalWidth]) return floor([d dimension] * container.width);
	if ([d isFractionalHeight]) return floor([d dimension] * container.height);
	return [d dimension];   // absolute or estimated (no self-sizing)
}

@implementation UICollectionViewCompositionalLayout {
	NSCollectionLayoutSection *_section;
	UICollectionViewCompositionalLayoutSectionProvider _provider;
	UICollectionViewCompositionalLayoutConfiguration *_config;
	MBPreparedLayoutStore *_st;
}
- (instancetype)initMacbox { self = [super init]; if (self) { _st = [MBPreparedLayoutStore new]; _config = [UICollectionViewCompositionalLayoutConfiguration new]; } return self; }
- (instancetype)initWithSection:(NSCollectionLayoutSection *)s { self = [self initMacbox]; if (self) _section = s; return self; }
- (instancetype)initWithSection:(NSCollectionLayoutSection *)s configuration:(UICollectionViewCompositionalLayoutConfiguration *)c { self = [self initWithSection:s]; if (self && c) _config = [c copy]; return self; }
- (instancetype)initWithSectionProvider:(UICollectionViewCompositionalLayoutSectionProvider)p { self = [self initMacbox]; if (self) _provider = [p copy]; return self; }
- (instancetype)initWithSectionProvider:(UICollectionViewCompositionalLayoutSectionProvider)p configuration:(UICollectionViewCompositionalLayoutConfiguration *)c { self = [self initWithSectionProvider:p]; if (self && c) _config = [c copy]; return self; }
- (UICollectionViewCompositionalLayoutConfiguration *)configuration { return _config; }
- (void)setConfiguration:(UICollectionViewCompositionalLayoutConfiguration *)c { _config = [c copy]; [self invalidateLayout]; }

// Places `group` in `frame`, consuming items from *next (up to n) of section s.
- (void)macbox_place:(NSCollectionLayoutGroup *)group frame:(CGRect)frame section:(NSInteger)s next:(NSInteger *)next count:(NSInteger)n
{
	BOOL vertical = [group macbox_vertical];
	NSInteger repeat = [group macbox_count];
	NSArray *subs = repeat > 0 ? [NSArray arrayWithObject:[group subitems][0]] : [group subitems];
	CGFloat spacing = [[group interItemSpacing] spacing];
	NSInteger slots = repeat > 0 ? repeat : (NSInteger)[subs count];
	CGFloat along = vertical ? frame.origin.y : frame.origin.x;
	for (NSInteger k = 0; k < slots && *next < n; k++) {
		NSCollectionLayoutItem *it = repeat > 0 ? subs[0] : subs[k];
		CGSize z;
		if (repeat > 0) {
			CGFloat len = ((vertical ? frame.size.height : frame.size.width) - spacing * (repeat - 1)) / repeat;
			CGFloat other = MBDim(vertical ? it.layoutSize.widthDimension : it.layoutSize.heightDimension, frame.size);
			z = vertical ? CGSizeMake(other, floor(len)) : CGSizeMake(floor(len), other);
		} else z = CGSizeMake(MBDim(it.layoutSize.widthDimension, frame.size), MBDim(it.layoutSize.heightDimension, frame.size));
		CGRect r = vertical ? CGRectMake(frame.origin.x, along, z.width, z.height) : CGRectMake(along, frame.origin.y, z.width, z.height);
		if ([it isKindOfClass:[NSCollectionLayoutGroup class]]) [self macbox_place:(NSCollectionLayoutGroup *)it frame:r section:s next:next count:n];
		else {
			NSDirectionalEdgeInsets in = it.contentInsets;
			UICollectionViewLayoutAttributes *a = [[[self class] layoutAttributesClass] layoutAttributesForCellWithIndexPath:[NSIndexPath indexPathForItem:*next inSection:s]];
			a.frame = CGRectMake(r.origin.x + in.leading, r.origin.y + in.top, fmax(0, r.size.width - in.leading - in.trailing), fmax(0, r.size.height - in.top - in.bottom));
			[_st add:a];
			(*next)++;
		}
		along += (vertical ? z.height : z.width) + spacing;
	}
}

- (CGFloat)macbox_boundary:(NSArray *)items top:(BOOL)top y:(CGFloat)y width:(CGFloat)W section:(NSInteger)s container:(CGSize)cs
{
	CGFloat h = 0;
	for (NSCollectionLayoutBoundarySupplementaryItem *b in items) {
		NSRectAlignment al = [b alignment];
		BOOL isTop = al == NSRectAlignmentTop || al == NSRectAlignmentTopLeading || al == NSRectAlignmentTopTrailing;
		BOOL isBottom = al == NSRectAlignmentBottom || al == NSRectAlignmentBottomLeading || al == NSRectAlignmentBottomTrailing;
		if ((top && !isTop) || (!top && !isBottom)) continue;
		CGFloat bw = MBDim(b.layoutSize.widthDimension, cs), bh = MBDim(b.layoutSize.heightDimension, cs);
		UICollectionViewLayoutAttributes *a = [[[self class] layoutAttributesClass] layoutAttributesForSupplementaryViewOfKind:[b elementKind] withIndexPath:[NSIndexPath indexPathForItem:0 inSection:s]];
		a.frame = CGRectMake(floor((W - bw) / 2), y + h, bw, bh);
		[_st add:a];
		h += bh;
	}
	return h;
}

- (void)prepareLayout
{
	[super prepareLayout];
	[_st reset];
	UICollectionView *cv = [self collectionView];
	if (cv == nil) return;
	CGSize B = [cv bounds].size;
	_st->preparedFor = B;
	MBLayoutEnvironment *env = [MBLayoutEnvironment new];
	env.container = [MBLayoutContainer new];
	env.container.contentSize = env.container.effectiveContentSize = B;
	CGFloat y = 0;
	NSInteger nsec = [cv numberOfSections];
	for (NSInteger s = 0; s < nsec; s++) {
		NSCollectionLayoutSection *sec = _provider ? _provider(s, env) : _section;
		if (sec == nil) continue;
		if (s > 0) y += [_config interSectionSpacing];
		NSDirectionalEdgeInsets in = sec.contentInsets;
		CGSize cs = CGSizeMake(fmax(0, B.width - in.leading - in.trailing), B.height);
		y += [self macbox_boundary:sec.boundarySupplementaryItems top:YES y:y width:B.width section:s container:B];
		y += in.top;
		NSInteger n = [cv numberOfItemsInSection:s], next = 0;
		NSCollectionLayoutGroup *g = sec.group;
		BOOL first = YES;
		while (next < n && g) {
			if (!first) y += sec.interGroupSpacing;
			first = NO;
			CGSize gz = CGSizeMake(MBDim(g.layoutSize.widthDimension, cs), MBDim(g.layoutSize.heightDimension, cs));
			NSInteger before = next;
			[self macbox_place:g frame:CGRectMake(in.leading, y, gz.width, gz.height) section:s next:&next count:n];
			y += gz.height;
			if (next == before) break; // an empty group would loop forever
		}
		y += in.bottom;
		y += [self macbox_boundary:sec.boundarySupplementaryItems top:NO y:y width:B.width section:s container:B];
	}
	_st->content = CGSizeMake(B.width, y);
	if (MBCT()) fprintf(stderr, "[uikit-collection] compositional layout: %lu elements, content %.0fx%.0f\n", (unsigned long)[_st->all count], B.width, y);
}
- (CGSize)collectionViewContentSize { return _st->content; }
- (NSArray *)layoutAttributesForElementsInRect:(CGRect)r { return [_st inRect:r]; }
- (UICollectionViewLayoutAttributes *)layoutAttributesForItemAtIndexPath:(NSIndexPath *)p { return _st->cells[MBCKeyOf(p)]; }
- (UICollectionViewLayoutAttributes *)layoutAttributesForSupplementaryViewOfKind:(NSString *)k atIndexPath:(NSIndexPath *)p { return _st->supps[MBSuppKey(k, p)]; }
- (BOOL)shouldInvalidateLayoutForBoundsChange:(CGRect)b { return !CGSizeEqualToSize(b.size, _st->preparedFor); }
@end

// =============================================================================================
@interface UICollectionReusableView ()
- (void)macbox_setReuseIdentifier:(NSString *)r;
@end

@implementation UICollectionReusableView {
	NSString *_rid;
}
- (NSString *)reuseIdentifier { return _rid; }
- (void)macbox_setReuseIdentifier:(NSString *)r { if (!_rid) _rid = [r copy]; }
- (void)prepareForReuse {}
- (void)applyLayoutAttributes:(UICollectionViewLayoutAttributes *)a {}
- (UICollectionViewLayoutAttributes *)preferredLayoutAttributesFittingAttributes:(UICollectionViewLayoutAttributes *)a { return a; }
@end

@implementation UICollectionViewCell {
	UIView *_contentView, *_backgroundView, *_selectedBackgroundView;
	BOOL _selected, _highlighted;
	id _config;
}
- (void)macbox_setUp
{
	_contentView = [[UIView alloc] initWithFrame:[self bounds]];
	[_contentView setAutoresizingMask:NSViewWidthSizable | NSViewHeightSizable];
	[self addSubview:_contentView];
}
- (instancetype)initWithFrame:(CGRect)frame { self = [super initWithFrame:frame]; if (self) [self macbox_setUp]; return self; }
- (instancetype)initWithCoder:(NSCoder *)c { self = [super initWithCoder:c]; if (self && _contentView == nil) [self macbox_setUp]; return self; }
- (UIView *)contentView { return _contentView; }
- (UIView *)backgroundView { return _backgroundView; }
- (void)setBackgroundView:(UIView *)v
{
	[_backgroundView removeFromSuperview];
	_backgroundView = v;
	if (v) { [v setFrame:[self bounds]]; [v setAutoresizingMask:NSViewWidthSizable | NSViewHeightSizable]; [self insertSubview:v atIndex:0]; }
}
- (UIView *)selectedBackgroundView { return _selectedBackgroundView; }
- (void)setSelectedBackgroundView:(UIView *)v { [_selectedBackgroundView removeFromSuperview]; _selectedBackgroundView = v; [self macbox_updateSelection]; }
- (void)macbox_updateSelection
{
	UIView *sb = _selectedBackgroundView;
	if (sb == nil) return;
	BOOL show = _selected || _highlighted;
	if (show && [sb superview] != self) {
		[sb setFrame:[self bounds]];
		[sb setAutoresizingMask:NSViewWidthSizable | NSViewHeightSizable];
		if (_backgroundView) [self insertSubview:sb aboveSubview:_backgroundView]; else [self insertSubview:sb atIndex:0];
	} else if (!show && [sb superview] == self) [sb removeFromSuperview];
	[self setNeedsDisplay:YES];
}
- (BOOL)isSelected { return _selected; }
- (void)setSelected:(BOOL)s { _selected = s; [self macbox_updateSelection]; }
- (BOOL)isHighlighted { return _highlighted; }
- (void)setHighlighted:(BOOL)h { _highlighted = h; [self macbox_updateSelection]; }
- (void)prepareForReuse { [super prepareForReuse]; _selected = _highlighted = NO; [self macbox_updateSelection]; }
- (id)contentConfiguration { return _config; }
- (void)setContentConfiguration:(id)c { _config = [c copy]; }
- (id)defaultContentConfiguration { Class k = NSClassFromString(@"UIListContentConfiguration"); return k ? [k performSelector:@selector(cellConfiguration)] : nil; }
- (void)layoutSubviews
{
	[super layoutSubviews];
	NSRect b = [self bounds];
	[_contentView setFrame:b];
	[_backgroundView setFrame:b];
	[_selectedBackgroundView setFrame:b];
}
@end

// =============================================================================================
@implementation UICollectionView {
	UICollectionViewLayout *_layout;
	__weak id<UICollectionViewDataSource> _dataSource;
	NSMutableDictionary *_registered, *_registeredSupp, *_reuse, *_visible, *_visibleSupp;
	NSMutableArray *_selected, *_counts;
	BOOL _needsReload, _needsPrepare, _tiling, _allowsSelection, _multi;
	UIView *_backgroundView;
	NSNumber *_touchKey;
	UICollectionViewCell *_trackingCell;
	int _batchDepth;
	NSMutableArray *_batchInserts, *_batchDeletes;
	NSMutableIndexSet *_batchInsertSections, *_batchDeleteSections;
}

- (instancetype)initWithFrame:(CGRect)frame collectionViewLayout:(UICollectionViewLayout *)layout
{
	self = [super initWithFrame:frame];
	if (self) {
		_registered = [NSMutableDictionary dictionary]; _registeredSupp = [NSMutableDictionary dictionary];
		_reuse = [NSMutableDictionary dictionary]; _visible = [NSMutableDictionary dictionary]; _visibleSupp = [NSMutableDictionary dictionary];
		_selected = [NSMutableArray array]; _counts = [NSMutableArray array];
		_allowsSelection = YES;
		_needsReload = YES;
		[self setBackgroundColor:[UIColor systemBackgroundColor]];
		[self setCollectionViewLayout:layout ?: [UICollectionViewFlowLayout new]];
	}
	return self;
}
- (instancetype)initWithFrame:(CGRect)frame { return [self initWithFrame:frame collectionViewLayout:[UICollectionViewFlowLayout new]]; }

- (UICollectionViewLayout *)collectionViewLayout { return _layout; }
- (void)setCollectionViewLayout:(UICollectionViewLayout *)l
{
	if (l == nil) [NSException raise:NSInvalidArgumentException format:@"UICollectionView must be initialized with a non-nil layout parameter"];
	[_layout macbox_setCollectionView:nil];
	_layout = l;
	[l macbox_setCollectionView:self];
	[self macbox_layoutInvalidated];
}
- (void)setCollectionViewLayout:(UICollectionViewLayout *)l animated:(BOOL)a { [self setCollectionViewLayout:l]; }
- (id<UICollectionViewDataSource>)dataSource { return _dataSource; }
- (void)setDataSource:(id<UICollectionViewDataSource>)d { _dataSource = d; [self reloadData]; }
- (id<UICollectionViewDelegate>)delegate { return (id<UICollectionViewDelegate>)[super delegate]; }
- (void)setDelegate:(id<UICollectionViewDelegate>)d { [super setDelegate:d]; [self macbox_layoutInvalidated]; }
- (UIView *)backgroundView { return _backgroundView; }
- (void)setBackgroundView:(UIView *)v { [_backgroundView removeFromSuperview]; _backgroundView = v; if (v) [self insertSubview:v atIndex:0]; [self setNeedsLayout]; }
- (BOOL)allowsSelection { return _allowsSelection; }
- (void)setAllowsSelection:(BOOL)v { _allowsSelection = v; }
- (BOOL)allowsMultipleSelection { return _multi; }
- (void)setAllowsMultipleSelection:(BOOL)v { _multi = v; }

- (void)macbox_layoutInvalidated { _needsPrepare = YES; [self setNeedsLayout]; MacboxUIKitScheduleUpdate(); }

// --- data -------------------------------------------------------------------------------------
- (NSArray *)macbox_countsFromSource
{
	id ds = _dataSource;
	NSInteger ns = [ds respondsToSelector:@selector(numberOfSectionsInCollectionView:)] ? [ds numberOfSectionsInCollectionView:self] : (ds ? 1 : 0);
	NSMutableArray *a = [NSMutableArray array];
	for (NSInteger s = 0; s < ns; s++) [a addObject:@([ds collectionView:self numberOfItemsInSection:s])];
	return a;
}
- (void)macbox_ensureLoaded { if (_needsReload) [self macbox_reloadNow]; }
- (NSInteger)numberOfSections { [self macbox_ensureLoaded]; return [_counts count]; }
- (NSInteger)numberOfItemsInSection:(NSInteger)s { [self macbox_ensureLoaded]; return s >= 0 && s < (NSInteger)[_counts count] ? [_counts[s] integerValue] : 0; }

- (void)macbox_prepare
{
	_needsPrepare = NO;
	[_layout prepareLayout];
	CGSize cs = [_layout collectionViewContentSize];
	[self setContentSize:cs];
	CGPoint o = [self contentOffset];
	CGSize b = [self bounds].size;
	CGPoint m = CGPointMake(fmax(0, cs.width - b.width), fmax(0, cs.height - b.height));
	if (o.x > m.x || o.y > m.y) [super setContentOffset:CGPointMake(fmin(o.x, m.x), fmin(o.y, m.y))];
}
- (void)macbox_dropAllVisible
{
	for (NSNumber *k in [_visible allKeys]) [self macbox_enqueue:k];
	for (NSString *k in [_visibleSupp allKeys]) { UICollectionReusableView *v = _visibleSupp[k]; [_visibleSupp removeObjectForKey:k]; [self macbox_pool:v]; }
}
- (void)macbox_reloadNow
{
	_needsReload = NO;
	[_counts setArray:[self macbox_countsFromSource]];
	[self macbox_dropAllVisible];
	[_selected removeAllObjects];
	[self macbox_prepare];
	if (MBCT()) fprintf(stderr, "[uikit-collection] reload: %lu sections\n", (unsigned long)[_counts count]);
	[self macbox_tile];
}
- (void)reloadData { _needsReload = YES; [self setNeedsLayout]; MacboxUIKitScheduleUpdate(); }
- (void)reloadSections:(NSIndexSet *)sections { [self reloadData]; }
- (void)reloadItemsAtIndexPaths:(NSArray *)paths
{
	[self macbox_ensureLoaded];
	for (NSIndexPath *p in paths) {
		NSNumber *k = MBCKeyOf(p);
		if (_visible[k]) [self macbox_enqueue:k];
	}
	[self macbox_prepare];
	[self macbox_tile];
}

// --- reuse ------------------------------------------------------------------------------------
- (void)registerClass:(Class)cls forCellWithReuseIdentifier:(NSString *)rid { if (cls) _registered[rid] = cls; else [_registered removeObjectForKey:rid]; }
- (void)registerNib:(id)nib forCellWithReuseIdentifier:(NSString *)rid { if (nib) _registered[rid] = nib; else [_registered removeObjectForKey:rid]; }
- (void)registerClass:(Class)cls forSupplementaryViewOfKind:(NSString *)kind withReuseIdentifier:(NSString *)rid
{
	NSString *k = [NSString stringWithFormat:@"%@/%@", kind, rid];
	if (cls) _registeredSupp[k] = cls; else [_registeredSupp removeObjectForKey:k];
}
- (void)registerNib:(id)nib forSupplementaryViewOfKind:(NSString *)kind withReuseIdentifier:(NSString *)rid
{
	NSString *k = [NSString stringWithFormat:@"%@/%@", kind, rid];
	if (nib) _registeredSupp[k] = nib; else [_registeredSupp removeObjectForKey:k];
}
static id MBInstantiate(id reg, Class want, CGRect frame)
{
	if ([reg isKindOfClass:[UINib class]]) {
		for (id o in [(UINib *)reg instantiateWithOwner:nil options:nil]) if ([o isKindOfClass:want]) { [o setFrame:frame]; return o; }
		return nil;
	}
	return [[(Class)reg alloc] initWithFrame:frame];
}
- (UICollectionReusableView *)macbox_dequeue:(NSString *)poolKey reg:(id)reg rid:(NSString *)rid want:(Class)want frame:(CGRect)frame what:(NSString *)what
{
	NSMutableArray *pool = _reuse[poolKey];
	UICollectionReusableView *v = [pool lastObject];
	if (v) {
		[pool removeLastObject];
		[v prepareForReuse];
		if (MBCT()) fprintf(stderr, "[uikit-collection] dequeue %s reused\n", [rid UTF8String]);
	} else {
		if (reg == nil) [NSException raise:NSInternalInconsistencyException format:@"could not dequeue a view of kind: %@ with identifier %@ - must register a nib or a class for the identifier or connect a prototype cell in a storyboard", what, rid];
		v = MBInstantiate(reg, want, frame);
		[v macbox_setReuseIdentifier:rid];
		if (MBCT()) fprintf(stderr, "[uikit-collection] dequeue %s new %s\n", [rid UTF8String], object_getClassName(v));
	}
	if (!CGRectIsEmpty(frame)) [v setFrame:frame];
	return v;
}
- (UICollectionViewCell *)dequeueReusableCellWithReuseIdentifier:(NSString *)rid forIndexPath:(NSIndexPath *)p
{
	UICollectionViewLayoutAttributes *a = [_layout layoutAttributesForItemAtIndexPath:p];
	return (UICollectionViewCell *)[self macbox_dequeue:[@"cell/" stringByAppendingString:rid] reg:_registered[rid] rid:rid want:[UICollectionViewCell class]
	                                             frame:a ? [a frame] : CGRectZero what:@"UICollectionElementKindCell"];
}
- (UICollectionReusableView *)dequeueReusableSupplementaryViewOfKind:(NSString *)kind withReuseIdentifier:(NSString *)rid forIndexPath:(NSIndexPath *)p
{
	UICollectionViewLayoutAttributes *a = [_layout layoutAttributesForSupplementaryViewOfKind:kind atIndexPath:p];
	NSString *k = [NSString stringWithFormat:@"%@/%@", kind, rid];
	return [self macbox_dequeue:k reg:_registeredSupp[k] rid:rid want:[UICollectionReusableView class] frame:a ? [a frame] : CGRectZero what:kind];
}
- (void)macbox_pool:(UICollectionReusableView *)v
{
	[v removeFromSuperview];
	NSString *rid = [v reuseIdentifier];
	if (rid == nil) return;
	NSString *k = [v isKindOfClass:[UICollectionViewCell class]] ? [@"cell/" stringByAppendingString:rid] : nil;
	if (k == nil) for (NSString *rk in _registeredSupp) if ([rk hasSuffix:[@"/" stringByAppendingString:rid]]) { k = rk; break; }
	if (k == nil) return;
	NSMutableArray *pool = _reuse[k];
	if (!pool) _reuse[k] = pool = [NSMutableArray array];
	if ([pool count] < 64) [pool addObject:v];
}
- (void)macbox_enqueue:(NSNumber *)key
{
	UICollectionViewCell *c = _visible[key];
	if (c == nil) return;
	[_visible removeObjectForKey:key];
	id<UICollectionViewDelegate> d = [self delegate];
	if ([d respondsToSelector:@selector(collectionView:didEndDisplayingCell:forItemAtIndexPath:)]) [d collectionView:self didEndDisplayingCell:c forItemAtIndexPath:MBCPath(key)];
	if (c == _trackingCell && [self isTracking]) { [c setHidden:YES]; return; } // keep the touched view in the responder chain
	[self macbox_pool:c];
}

// --- tiling -----------------------------------------------------------------------------------
- (void)macbox_tile
{
	if (_tiling || _needsReload) return;
	_tiling = YES;
	[_backgroundView setFrame:[self bounds]];
	NSRect vis = [self bounds];
	NSArray *attrs = [_layout layoutAttributesForElementsInRect:vis] ?: @[];
	NSMutableSet *needCells = [NSMutableSet set], *needSupp = [NSMutableSet set];
	id ds = _dataSource;
	id<UICollectionViewDelegate> d = [self delegate];
	for (UICollectionViewLayoutAttributes *a in attrs) {
		if ([a isHidden]) continue;
		NSIndexPath *p = [a indexPath];
		if ([a representedElementCategory] == UICollectionElementCategoryCell) {
			if ([p section] >= (NSInteger)[_counts count] || [p item] >= [_counts[[p section]] integerValue]) continue;
			NSNumber *k = MBCKeyOf(p);
			[needCells addObject:k];
			UICollectionViewCell *c = _visible[k];
			if (c == nil) {
				c = [ds collectionView:self cellForItemAtIndexPath:p];
				if (c == nil) {
					fprintf(stderr, "[macbox-uikit] UICollectionView dataSource returned a nil cell for item %ld section %ld\n", (long)[p item], (long)[p section]);
					c = [[UICollectionViewCell alloc] initWithFrame:[a frame]];
				}
				_visible[k] = c;
				[c setHidden:NO];
				[c setFrame:[a frame]];
				[c applyLayoutAttributes:a];
				[c setSelected:[_selected containsObject:k]];
				if ([c superview] != self) {
					if (_backgroundView) [self insertSubview:c aboveSubview:_backgroundView]; else [self addSubview:c];
				}
				if ([d respondsToSelector:@selector(collectionView:willDisplayCell:forItemAtIndexPath:)]) [d collectionView:self willDisplayCell:c forItemAtIndexPath:p];
			} else if (!NSEqualRects([c frame], [a frame])) [c setFrame:[a frame]];
			[c setAlpha:[a alpha]];
		} else if ([a representedElementCategory] == UICollectionElementCategorySupplementaryView) {
			NSString *k = MBSuppKey([a representedElementKind], p);
			[needSupp addObject:k];
			UICollectionReusableView *v = _visibleSupp[k];
			if (v == nil) {
				if (![ds respondsToSelector:@selector(collectionView:viewForSupplementaryElementOfKind:atIndexPath:)]) continue;
				v = [ds collectionView:self viewForSupplementaryElementOfKind:[a representedElementKind] atIndexPath:p];
				if (v == nil) continue;
				_visibleSupp[k] = v;
				[v setFrame:[a frame]];
				[v applyLayoutAttributes:a];
				if ([v superview] != self) [self addSubview:v];
				if ([d respondsToSelector:@selector(collectionView:willDisplaySupplementaryView:forElementKind:atIndexPath:)])
					[d collectionView:self willDisplaySupplementaryView:v forElementKind:[a representedElementKind] atIndexPath:p];
			} else if (!NSEqualRects([v frame], [a frame])) [v setFrame:[a frame]];
		}
	}
	for (NSNumber *k in [_visible allKeys]) if (![needCells containsObject:k]) [self macbox_enqueue:k];
	for (NSString *k in [_visibleSupp allKeys]) if (![needSupp containsObject:k]) { UICollectionReusableView *v = _visibleSupp[k]; [_visibleSupp removeObjectForKey:k]; [self macbox_pool:v]; }
	_tiling = NO;
}

- (void)layoutSubviews
{
	if (_needsReload) { [self macbox_reloadNow]; return; }
	if (_needsPrepare || [_layout shouldInvalidateLayoutForBoundsChange:[self bounds]]) [self macbox_prepare];
	[self macbox_tile];
}
- (void)setContentOffset:(CGPoint)o
{
	[super setContentOffset:o];
	if (!_needsReload) {
		if ([_layout shouldInvalidateLayoutForBoundsChange:[self bounds]]) [self macbox_prepare];
		[self macbox_tile];
	}
}
- (void)setFrameSize:(NSSize)s { [super setFrameSize:s]; _needsPrepare = YES; [self setNeedsLayout]; }

// --- queries ----------------------------------------------------------------------------------
- (NSArray *)visibleCells { [self macbox_ensureLoaded]; return [_visible allValues]; }
- (NSArray *)indexPathsForVisibleItems
{
	[self macbox_ensureLoaded];
	NSMutableArray *a = [NSMutableArray array];
	for (NSNumber *k in [[_visible allKeys] sortedArrayUsingSelector:@selector(compare:)]) [a addObject:MBCPath(k)];
	return a;
}
- (UICollectionViewCell *)cellForItemAtIndexPath:(NSIndexPath *)p { [self macbox_ensureLoaded]; return _visible[MBCKeyOf(p)]; }
- (NSIndexPath *)indexPathForCell:(UICollectionViewCell *)cell
{
	for (NSNumber *k in _visible) if (_visible[k] == cell) return MBCPath(k);
	return nil;
}
- (NSIndexPath *)indexPathForItemAtPoint:(CGPoint)p
{
	[self macbox_ensureLoaded];
	for (UICollectionViewLayoutAttributes *a in [_layout layoutAttributesForElementsInRect:CGRectMake(p.x - 1, p.y - 1, 2, 2)])
		if ([a representedElementCategory] == UICollectionElementCategoryCell && CGRectContainsPoint([a frame], p)) return [a indexPath];
	return nil;
}
- (UICollectionViewLayoutAttributes *)layoutAttributesForItemAtIndexPath:(NSIndexPath *)p { [self macbox_ensureLoaded]; return [_layout layoutAttributesForItemAtIndexPath:p]; }
- (UICollectionViewLayoutAttributes *)layoutAttributesForSupplementaryElementOfKind:(NSString *)k atIndexPath:(NSIndexPath *)p { [self macbox_ensureLoaded]; return [_layout layoutAttributesForSupplementaryViewOfKind:k atIndexPath:p]; }
- (NSArray *)visibleSupplementaryViewsOfKind:(NSString *)kind
{
	NSMutableArray *a = [NSMutableArray array];
	for (NSString *k in _visibleSupp) if ([k hasPrefix:[kind stringByAppendingString:@"|"]]) [a addObject:_visibleSupp[k]];
	return a;
}
- (UICollectionReusableView *)supplementaryViewForElementKind:(NSString *)kind atIndexPath:(NSIndexPath *)p { return _visibleSupp[MBSuppKey(kind, p)]; }

// --- updates ----------------------------------------------------------------------------------
- (void)macbox_beginBatch
{
	if (_batchDepth++ > 0) return;
	[self macbox_ensureLoaded];
	_batchInserts = [NSMutableArray array]; _batchDeletes = [NSMutableArray array];
	_batchInsertSections = [NSMutableIndexSet indexSet]; _batchDeleteSections = [NSMutableIndexSet indexSet];
}
- (void)macbox_endBatch
{
	if (--_batchDepth > 0) return;
	NSArray *old = [_counts copy], *now = [self macbox_countsFromSource];
	NSInteger expectSections = (NSInteger)[old count] + (NSInteger)[_batchInsertSections count] - (NSInteger)[_batchDeleteSections count];
	if ((NSInteger)[now count] != expectSections)
		[NSException raise:NSInternalInconsistencyException format:@"Invalid update: invalid number of sections. The number of sections contained in the collection view after the update (%lu) must be equal to the number of sections contained in the collection view before the update (%lu), plus or minus the number of sections inserted or deleted (%lu inserted, %lu deleted).",
		 (unsigned long)[now count], (unsigned long)[old count], (unsigned long)[_batchInsertSections count], (unsigned long)[_batchDeleteSections count]];
	// item counts of sections that survive, mapped old -> new index
	NSInteger ni = 0;
	for (NSInteger os = 0; os < (NSInteger)[old count]; os++) {
		if ([_batchDeleteSections containsIndex:os]) continue;
		while ([_batchInsertSections containsIndex:ni]) ni++;
		if (ni >= (NSInteger)[now count]) break;
		NSInteger ins = 0, del = 0;
		for (NSIndexPath *p in _batchInserts) if ([p section] == ni) ins++;
		for (NSIndexPath *p in _batchDeletes) if ([p section] == os) del++;
		NSInteger before = [old[os] integerValue], after = [now[ni] integerValue];
		if (after != before + ins - del)
			[NSException raise:NSInternalInconsistencyException format:@"Invalid update: invalid number of items in section %ld. The number of items contained in an existing section after the update (%ld) must be equal to the number of items contained in that section before the update (%ld), plus or minus the number of items inserted or deleted from that section (%ld inserted, %ld deleted) and plus or minus the number of items moved into or out of that section (0 moved in, 0 moved out).",
			 (long)ni, (long)after, (long)before, (long)ins, (long)del];
		ni++;
	}
	if (MBCT()) fprintf(stderr, "[uikit-collection] update: +%lu -%lu items, +%lu -%lu sections\n", (unsigned long)[_batchInserts count], (unsigned long)[_batchDeletes count],
	                     (unsigned long)[_batchInsertSections count], (unsigned long)[_batchDeleteSections count]);
	[_counts setArray:now];
	[self macbox_dropAllVisible];
	[_selected removeAllObjects];
	_batchInserts = _batchDeletes = nil; _batchInsertSections = _batchDeleteSections = nil;
	[self macbox_prepare];
	[self macbox_tile];
	MacboxUIKitScheduleUpdate();
}
- (void)insertItemsAtIndexPaths:(NSArray *)paths { [self macbox_beginBatch]; [_batchInserts addObjectsFromArray:paths]; [self macbox_endBatch]; }
- (void)deleteItemsAtIndexPaths:(NSArray *)paths { [self macbox_beginBatch]; [_batchDeletes addObjectsFromArray:paths]; [self macbox_endBatch]; }
- (void)insertSections:(NSIndexSet *)s { [self macbox_beginBatch]; [_batchInsertSections addIndexes:s]; [self macbox_endBatch]; }
- (void)deleteSections:(NSIndexSet *)s { [self macbox_beginBatch]; [_batchDeleteSections addIndexes:s]; [self macbox_endBatch]; }
- (void)moveItemAtIndexPath:(NSIndexPath *)from toIndexPath:(NSIndexPath *)to { [self macbox_beginBatch]; [_batchDeletes addObject:from]; [_batchInserts addObject:to]; [self macbox_endBatch]; }
- (void)performBatchUpdates:(void (^)(void))updates completion:(void (^)(BOOL))completion
{
	[self macbox_beginBatch];
	@try { if (updates) updates(); }
	@finally { [self macbox_endBatch]; }
	if (completion) { void (^c)(BOOL) = [completion copy]; MacboxUIKitRunSoon(^{ c(YES); }); }
}

// --- selection --------------------------------------------------------------------------------
- (NSArray *)indexPathsForSelectedItems
{
	NSMutableArray *a = [NSMutableArray array];
	for (NSNumber *k in _selected) [a addObject:MBCPath(k)];
	return a;
}
- (void)macbox_setSelected:(BOOL)sel key:(NSNumber *)k
{
	if (sel) { if (![_selected containsObject:k]) [_selected addObject:k]; }
	else [_selected removeObject:k];
	[_visible[k] setSelected:sel];
}
- (void)selectItemAtIndexPath:(NSIndexPath *)p animated:(BOOL)a scrollPosition:(UICollectionViewScrollPosition)pos
{
	if (p == nil) { for (NSNumber *k in [_selected copy]) [self macbox_setSelected:NO key:k]; return; }
	if (!_multi) for (NSNumber *k in [_selected copy]) [self macbox_setSelected:NO key:k];
	[self macbox_setSelected:YES key:MBCKeyOf(p)];
	if (pos != UICollectionViewScrollPositionNone) [self scrollToItemAtIndexPath:p atScrollPosition:pos animated:a];
}
- (void)deselectItemAtIndexPath:(NSIndexPath *)p animated:(BOOL)a { [self macbox_setSelected:NO key:MBCKeyOf(p)]; }
- (void)macbox_userSelect:(NSIndexPath *)p
{
	id<UICollectionViewDelegate> d = [self delegate];
	NSNumber *k = MBCKeyOf(p);
	if (_multi && [_selected containsObject:k]) {
		if ([d respondsToSelector:@selector(collectionView:shouldDeselectItemAtIndexPath:)] && ![d collectionView:self shouldDeselectItemAtIndexPath:p]) return;
		[self macbox_setSelected:NO key:k];
		if (MBCT()) fprintf(stderr, "[uikit-collection] deselect %ld-%ld\n", (long)[p section], (long)[p item]);
		if ([d respondsToSelector:@selector(collectionView:didDeselectItemAtIndexPath:)]) [d collectionView:self didDeselectItemAtIndexPath:p];
		return;
	}
	if ([d respondsToSelector:@selector(collectionView:shouldSelectItemAtIndexPath:)] && ![d collectionView:self shouldSelectItemAtIndexPath:p]) return;
	if (!_multi) for (NSNumber *o in [_selected copy]) if (![o isEqual:k]) {
		[self macbox_setSelected:NO key:o];
		if ([d respondsToSelector:@selector(collectionView:didDeselectItemAtIndexPath:)]) [d collectionView:self didDeselectItemAtIndexPath:MBCPath(o)];
	}
	[self macbox_setSelected:YES key:k];
	if (MBCT()) fprintf(stderr, "[uikit-collection] select %ld-%ld\n", (long)[p section], (long)[p item]);
	if ([d respondsToSelector:@selector(collectionView:didSelectItemAtIndexPath:)]) [d collectionView:self didSelectItemAtIndexPath:p];
}
- (void)scrollToItemAtIndexPath:(NSIndexPath *)p atScrollPosition:(UICollectionViewScrollPosition)pos animated:(BOOL)animated
{
	[self macbox_ensureLoaded];
	if (_needsPrepare) [self macbox_prepare];
	UICollectionViewLayoutAttributes *a = [_layout layoutAttributesForItemAtIndexPath:p];
	if (a == nil) return;
	CGRect f = [a frame], b = [self bounds];
	CGPoint o = b.origin;
	if (pos & UICollectionViewScrollPositionTop) o.y = f.origin.y;
	else if (pos & UICollectionViewScrollPositionCenteredVertically) o.y = CGRectGetMidY(f) - b.size.height / 2;
	else if (pos & UICollectionViewScrollPositionBottom) o.y = CGRectGetMaxY(f) - b.size.height;
	if (pos & UICollectionViewScrollPositionLeft) o.x = f.origin.x;
	else if (pos & UICollectionViewScrollPositionCenteredHorizontally) o.x = CGRectGetMidX(f) - b.size.width / 2;
	else if (pos & UICollectionViewScrollPositionRight) o.x = CGRectGetMaxX(f) - b.size.width;
	if (pos == UICollectionViewScrollPositionNone) { [self scrollRectToVisible:f animated:animated]; return; }
	CGSize cs = [self contentSize];
	o.x = fmin(fmax(0, o.x), fmax(0, cs.width - b.size.width));
	o.y = fmin(fmax(0, o.y), fmax(0, cs.height - b.size.height));
	[self setContentOffset:o animated:animated];
}

// --- touches ----------------------------------------------------------------------------------
- (void)touchesBegan:(NSSet *)touches withEvent:(UIEvent *)event
{
	[self macbox_ensureLoaded];
	[super touchesBegan:touches withEvent:event];
	_touchKey = nil;
	_trackingCell = nil;
	if (!_allowsSelection) return;
	NSIndexPath *ip = [self indexPathForItemAtPoint:[[touches anyObject] locationInView:self]];
	if (ip == nil) return;
	_trackingCell = _visible[MBCKeyOf(ip)];
	id<UICollectionViewDelegate> d = [self delegate];
	if ([d respondsToSelector:@selector(collectionView:shouldHighlightItemAtIndexPath:)] && ![d collectionView:self shouldHighlightItemAtIndexPath:ip]) return;
	_touchKey = MBCKeyOf(ip);
	[_trackingCell setHighlighted:YES];
	if ([d respondsToSelector:@selector(collectionView:didHighlightItemAtIndexPath:)]) [d collectionView:self didHighlightItemAtIndexPath:ip];
}
- (void)macbox_unhighlight
{
	if (_touchKey == nil) return;
	[_visible[_touchKey] setHighlighted:NO];
	id<UICollectionViewDelegate> d = [self delegate];
	if ([d respondsToSelector:@selector(collectionView:didUnhighlightItemAtIndexPath:)]) [d collectionView:self didUnhighlightItemAtIndexPath:MBCPath(_touchKey)];
}
- (void)touchesMoved:(NSSet *)touches withEvent:(UIEvent *)event
{
	[super touchesMoved:touches withEvent:event];
	if ([self isDragging] && _touchKey) { [self macbox_unhighlight]; _touchKey = nil; }
}
- (void)touchesEnded:(NSSet *)touches withEvent:(UIEvent *)event
{
	BOOL dragged = [self isDragging];
	[super touchesEnded:touches withEvent:event];
	NSNumber *k = _touchKey;
	[self macbox_unhighlight];
	_touchKey = nil;
	UICollectionViewCell *tc = _trackingCell;
	_trackingCell = nil;
	if ([tc isHidden] && ![[_visible allValues] containsObject:tc]) [self macbox_pool:tc];
	if (!dragged && k) [self macbox_userSelect:MBCPath(k)];
	[self macbox_tile];
}
- (void)touchesCancelled:(NSSet *)touches withEvent:(UIEvent *)event
{
	[super touchesCancelled:touches withEvent:event];
	[self macbox_unhighlight];
	_touchKey = nil;
	_trackingCell = nil;
	[self macbox_tile];
}
@end

// =============================================================================================
@implementation UICollectionViewController {
	UICollectionViewLayout *_initialLayout;
	BOOL _noClear;
}
- (instancetype)initWithCollectionViewLayout:(UICollectionViewLayout *)layout
{
	self = [super init];
	if (self) _initialLayout = layout;
	return self;
}
- (instancetype)init { return [self initWithCollectionViewLayout:[UICollectionViewFlowLayout new]]; }
- (void)loadView
{
	UICollectionView *cv = [[UICollectionView alloc] initWithFrame:CGRectMake(0, 0, 320, 480) collectionViewLayout:_initialLayout ?: [UICollectionViewFlowLayout new]];
	cv.dataSource = self;
	cv.delegate = self;
	[self setView:cv];
}
- (UICollectionView *)collectionView { UIView *v = [self view]; return [v isKindOfClass:[UICollectionView class]] ? (UICollectionView *)v : nil; }
- (void)setCollectionView:(UICollectionView *)cv { [self setView:cv]; }
- (UICollectionViewLayout *)collectionViewLayout { return [[self collectionView] collectionViewLayout] ?: _initialLayout; }
- (BOOL)clearsSelectionOnViewWillAppear { return !_noClear; }
- (void)setClearsSelectionOnViewWillAppear:(BOOL)v { _noClear = !v; }
- (void)viewWillAppear:(BOOL)animated
{
	[super viewWillAppear:animated];
	if (!_noClear) for (NSIndexPath *p in [[self collectionView] indexPathsForSelectedItems]) [[self collectionView] deselectItemAtIndexPath:p animated:animated];
}
- (NSInteger)collectionView:(UICollectionView *)cv numberOfItemsInSection:(NSInteger)section { return 0; }
- (UICollectionViewCell *)collectionView:(UICollectionView *)cv cellForItemAtIndexPath:(NSIndexPath *)p { return nil; }
@end
