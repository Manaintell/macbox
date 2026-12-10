// uikit_collection.m - UICollectionView test app (plain UIKit source).
//
// A UINavigationController with a UICollectionViewController: a flow layout of 80x80 items
// (spacing 10, section inset 10, 30-point section headers) over two sections of 60 and 40
// coloured cells labelled "<section>-<item>". Bar buttons: "+" inserts an item at 0-0 through
// performBatchUpdates, "Bad" makes an inconsistent update (the exception is logged), "Multi"
// toggles multiple selection, "Comp" switches to a compositional layout (hero item plus two
// stacked items per 120-point group, 40-point boundary header). Logs: "ATTR ...", "CELL ...",
// "SELECT/DESELECT s-i", "SCROLL ...", "ITEMS ...", "EXC ...".
#import <UIKit/UIKit.h>
#include <stdio.h>

static void say(NSString *fmt, ...) NS_FORMAT_FUNCTION(1, 2);
static void say(NSString *fmt, ...)
{
	va_list ap; va_start(ap, fmt);
	NSString *s = [[NSString alloc] initWithFormat:fmt arguments:ap];
	va_end(ap);
	printf("%s\n", [s UTF8String]); fflush(stdout);
}
static NSString *R(CGRect r) { return [NSString stringWithFormat:@"%.0f,%.0f,%.0f,%.0f", r.origin.x, r.origin.y, r.size.width, r.size.height]; }

@interface TileCell : UICollectionViewCell
@property (nonatomic, strong) UILabel *label;
@end
@implementation TileCell
- (instancetype)initWithFrame:(CGRect)frame
{
	self = [super initWithFrame:frame];
	self.backgroundView = [[UIView alloc] initWithFrame:self.bounds];
	UIView *sel = [[UIView alloc] initWithFrame:self.bounds];
	sel.backgroundColor = [UIColor blackColor];
	self.selectedBackgroundView = sel;
	self.label = [[UILabel alloc] initWithFrame:self.contentView.bounds];
	self.label.textAlignment = NSTextAlignmentCenter;
	self.label.textColor = [UIColor whiteColor];
	self.label.font = [UIFont boldSystemFontOfSize:15];
	self.label.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
	[self.contentView addSubview:self.label];
	return self;
}
@end

@interface Header : UICollectionReusableView
@property (nonatomic, strong) UILabel *label;
@end
@implementation Header
- (instancetype)initWithFrame:(CGRect)frame
{
	self = [super initWithFrame:frame];
	self.backgroundColor = [UIColor systemGray5Color];
	self.label = [[UILabel alloc] initWithFrame:CGRectMake(10, 0, 300, frame.size.height)];
	self.label.font = [UIFont boldSystemFontOfSize:15];
	[self addSubview:self.label];
	return self;
}
@end

@interface GalleryVC : UICollectionViewController
@property (nonatomic, strong) NSMutableArray<NSNumber *> *counts;
@property (nonatomic, strong) NSMutableSet *seen;
@property (nonatomic) int created, reused, inserted;
@end
@implementation GalleryVC
- (void)viewDidLoad
{
	[super viewDidLoad];
	self.title = @"Gallery";
	self.counts = [@[@60, @40] mutableCopy];
	self.seen = [NSMutableSet set];
	[self.collectionView registerClass:[TileCell class] forCellWithReuseIdentifier:@"Tile"];
	[self.collectionView registerClass:[Header class] forSupplementaryViewOfKind:UICollectionElementKindSectionHeader withReuseIdentifier:@"Header"];
	self.navigationItem.rightBarButtonItems = @[
		[[UIBarButtonItem alloc] initWithBarButtonSystemItem:UIBarButtonSystemItemAdd target:self action:@selector(add:)],
		[[UIBarButtonItem alloc] initWithTitle:@"Bad" style:UIBarButtonItemStylePlain target:self action:@selector(bad:)]];
	self.navigationItem.leftBarButtonItems = @[
		[[UIBarButtonItem alloc] initWithTitle:@"Multi" style:UIBarButtonItemStylePlain target:self action:@selector(multi:)],
		[[UIBarButtonItem alloc] initWithTitle:@"Comp" style:UIBarButtonItemStylePlain target:self action:@selector(comp:)]];
}
- (void)logAttrs:(NSString *)tag items:(NSArray *)items
{
	for (NSArray *si in items) {
		NSIndexPath *p = [NSIndexPath indexPathForItem:[si[1] integerValue] inSection:[si[0] integerValue]];
		say(@"ATTR %@ %@-%@ %@", tag, si[0], si[1], R([self.collectionView layoutAttributesForItemAtIndexPath:p].frame));
	}
}
- (void)viewDidAppear:(BOOL)animated
{
	[super viewDidAppear:animated];
	UICollectionView *cv = self.collectionView;
	[cv layoutIfNeeded];
	say(@"READY cv=%@ content=%.0fx%.0f sections=%ld items=%ld,%ld", R(cv.frame), cv.contentSize.width, cv.contentSize.height,
	    (long)cv.numberOfSections, (long)[cv numberOfItemsInSection:0], (long)[cv numberOfItemsInSection:1]);
	[self logAttrs:@"flow" items:@[@[@0, @0], @[@0, @1], @[@0, @3], @[@0, @4], @[@0, @59], @[@1, @0]]];
	say(@"ATTR flow header0 %@ header1 %@",
	    R([cv layoutAttributesForSupplementaryElementOfKind:UICollectionElementKindSectionHeader atIndexPath:[NSIndexPath indexPathForItem:0 inSection:0]].frame),
	    R([cv layoutAttributesForSupplementaryElementOfKind:UICollectionElementKindSectionHeader atIndexPath:[NSIndexPath indexPathForItem:0 inSection:1]].frame));
	say(@"CELL created=%d reused=%d visible=%lu", self.created, self.reused, (unsigned long)cv.visibleCells.count);
}
- (NSInteger)numberOfSectionsInCollectionView:(UICollectionView *)cv { return self.counts.count; }
- (NSInteger)collectionView:(UICollectionView *)cv numberOfItemsInSection:(NSInteger)s { return [self.counts[s] integerValue]; }
- (UICollectionViewCell *)collectionView:(UICollectionView *)cv cellForItemAtIndexPath:(NSIndexPath *)p
{
	TileCell *c = [cv dequeueReusableCellWithReuseIdentifier:@"Tile" forIndexPath:p];
	NSValue *k = [NSValue valueWithNonretainedObject:c];
	if ([self.seen containsObject:k]) self.reused++; else { [self.seen addObject:k]; self.created++; }
	c.backgroundView.backgroundColor = [UIColor colorWithHue:(p.item % 12) / 12.0 saturation:0.6 brightness:0.85 alpha:1];
	c.label.text = [NSString stringWithFormat:@"%ld-%ld", (long)p.section, (long)p.item];
	return c;
}
- (UICollectionReusableView *)collectionView:(UICollectionView *)cv viewForSupplementaryElementOfKind:(NSString *)kind atIndexPath:(NSIndexPath *)p
{
	Header *h = [cv dequeueReusableSupplementaryViewOfKind:kind withReuseIdentifier:@"Header" forIndexPath:p];
	h.label.text = [NSString stringWithFormat:@"Section %ld", (long)p.section];
	return h;
}
- (void)collectionView:(UICollectionView *)cv didSelectItemAtIndexPath:(NSIndexPath *)p
{
	say(@"SELECT %ld-%ld selected=%lu", (long)p.section, (long)p.item, (unsigned long)cv.indexPathsForSelectedItems.count);
}
- (void)collectionView:(UICollectionView *)cv didDeselectItemAtIndexPath:(NSIndexPath *)p { say(@"DESELECT %ld-%ld", (long)p.section, (long)p.item); }
- (void)scrollViewDidEndDragging:(UIScrollView *)sv willDecelerate:(BOOL)d
{
	UICollectionView *cv = self.collectionView;
	NSArray *vis = cv.indexPathsForVisibleItems;
	NSIndexPath *first = vis.firstObject;
	say(@"SCROLL offset=%.0f visible=%lu first=%ld-%ld created=%d reused=%d subviews=%lu", cv.contentOffset.y, (unsigned long)vis.count,
	    (long)first.section, (long)first.item, self.created, self.reused, (unsigned long)cv.subviews.count);
}
- (void)add:(id)s
{
	[self.collectionView performBatchUpdates:^{
		self.counts[0] = @([self.counts[0] integerValue] + 1);
		[self.collectionView insertItemsAtIndexPaths:@[[NSIndexPath indexPathForItem:0 inSection:0]]];
	} completion:^(BOOL finished) { say(@"ITEMS batch completion finished=%d", finished); }];
	say(@"ITEMS %ld %ld", (long)[self.collectionView numberOfItemsInSection:0], (long)[self.collectionView numberOfItemsInSection:1]);
}
- (void)bad:(id)s
{
	@try { [self.collectionView insertItemsAtIndexPaths:@[[NSIndexPath indexPathForItem:0 inSection:1]]]; }
	@catch (NSException *e) { say(@"EXC %@ %@", e.name, [e.reason substringToIndex:MIN((NSUInteger)60, e.reason.length)]); }
}
- (void)multi:(id)s
{
	self.collectionView.allowsMultipleSelection = !self.collectionView.allowsMultipleSelection;
	say(@"MULTI %d", self.collectionView.allowsMultipleSelection);
}
- (void)comp:(id)s
{
	NSCollectionLayoutItem *hero = [NSCollectionLayoutItem itemWithLayoutSize:[NSCollectionLayoutSize sizeWithWidthDimension:[NSCollectionLayoutDimension fractionalWidthDimension:0.5]
	                                                                                                       heightDimension:[NSCollectionLayoutDimension fractionalHeightDimension:1]]];
	NSCollectionLayoutItem *small = [NSCollectionLayoutItem itemWithLayoutSize:[NSCollectionLayoutSize sizeWithWidthDimension:[NSCollectionLayoutDimension fractionalWidthDimension:1]
	                                                                                                        heightDimension:[NSCollectionLayoutDimension fractionalHeightDimension:0.5]]];
	small.contentInsets = NSDirectionalEdgeInsetsMake(2, 2, 2, 2);
	NSCollectionLayoutGroup *pair = [NSCollectionLayoutGroup verticalGroupWithLayoutSize:[NSCollectionLayoutSize sizeWithWidthDimension:[NSCollectionLayoutDimension fractionalWidthDimension:0.5]
	                                                                                                                  heightDimension:[NSCollectionLayoutDimension fractionalHeightDimension:1]]
	                                                                          subitem:small count:2];
	NSCollectionLayoutGroup *group = [NSCollectionLayoutGroup horizontalGroupWithLayoutSize:[NSCollectionLayoutSize sizeWithWidthDimension:[NSCollectionLayoutDimension fractionalWidthDimension:1]
	                                                                                                                     heightDimension:[NSCollectionLayoutDimension absoluteDimension:120]]
	                                                                            subitems:@[hero, pair]];
	NSCollectionLayoutSection *section = [NSCollectionLayoutSection sectionWithGroup:group];
	section.contentInsets = NSDirectionalEdgeInsetsMake(8, 8, 8, 8);
	section.interGroupSpacing = 8;
	section.boundarySupplementaryItems = @[[NSCollectionLayoutBoundarySupplementaryItem boundarySupplementaryItemWithLayoutSize:
		[NSCollectionLayoutSize sizeWithWidthDimension:[NSCollectionLayoutDimension fractionalWidthDimension:1] heightDimension:[NSCollectionLayoutDimension absoluteDimension:40]]
		elementKind:UICollectionElementKindSectionHeader alignment:NSRectAlignmentTop]];
	self.collectionView.collectionViewLayout = [[UICollectionViewCompositionalLayout alloc] initWithSection:section];
	[self.collectionView setContentOffset:CGPointZero];
	[self.collectionView layoutIfNeeded];
	[self logAttrs:@"comp" items:@[@[@0, @0], @[@0, @1], @[@0, @2], @[@0, @3]]];
	say(@"ATTR comp header0 %@ content=%.0fx%.0f visible=%lu",
	    R([self.collectionView layoutAttributesForSupplementaryElementOfKind:UICollectionElementKindSectionHeader atIndexPath:[NSIndexPath indexPathForItem:0 inSection:0]].frame),
	    self.collectionView.contentSize.width, self.collectionView.contentSize.height, (unsigned long)self.collectionView.visibleCells.count);
}
@end

@interface AppDelegate : UIResponder <UIApplicationDelegate>
@property (nonatomic, strong) UIWindow *window;
@end
@implementation AppDelegate
- (BOOL)application:(UIApplication *)app didFinishLaunchingWithOptions:(NSDictionary *)o
{
	UICollectionViewFlowLayout *flow = [UICollectionViewFlowLayout new];
	flow.itemSize = CGSizeMake(80, 80);
	flow.minimumInteritemSpacing = 10;
	flow.minimumLineSpacing = 10;
	flow.sectionInset = UIEdgeInsetsMake(10, 10, 10, 10);
	flow.headerReferenceSize = CGSizeMake(0, 30);
	GalleryVC *g = [[GalleryVC alloc] initWithCollectionViewLayout:flow];
	self.window = [[UIWindow alloc] initWithFrame:[UIScreen mainScreen].bounds];
	self.window.rootViewController = [[UINavigationController alloc] initWithRootViewController:g];
	[self.window makeKeyAndVisible];
	return YES;
}
@end

int main(int argc, char *argv[]) { @autoreleasepool { return UIApplicationMain(argc, argv, nil, @"AppDelegate"); } }
