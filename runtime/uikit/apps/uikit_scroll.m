// uikit_scroll.m - scroll view extras and pickers (plain UIKit source), on the full 393x852 screen.
// A segmented control at the bottom (y 778) switches three pages:
//   Scroll   UISearchBar under the status bar (shows Cancel while editing); a 3-page paging
//            UIScrollView (y 120..240); a zooming UIScrollView (y 260..460, image 393x200, zoom
//            1..4) with buttons "Zoom2" (setZoomScale:2 animated:YES) and "Rect" (zoomToRect).
//   Pickers  UIPickerView (fruit, number) at y 60; UIDatePicker (date mode, 15 March 2026) at y 300;
//            button "Time" switches it to time mode (12:00).
//   Refresh  a full-screen UITableView (30 rows) with a UIRefreshControl; the refresh adds a row and
//            ends after 1 s. Its content starts under the status bar through adjustedContentInset.
//            Button "Jump" scrolls to offset 500 animated.
// Logs: "SEARCH ...", "PAGE ...", "ZOOM ...", "PICK ...", "DATE ...", "TABLE ...", "REFRESH ...".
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
static NSString *I(UIEdgeInsets i) { return [NSString stringWithFormat:@"%.0f,%.0f,%.0f,%.0f", i.top, i.left, i.bottom, i.right]; }

static UIImage *Checker(CGSize size, CGFloat cell)
{
	UIGraphicsBeginImageContextWithOptions(size, NO, 1);
	CGContextRef c = UIGraphicsGetCurrentContext();
	for (int y = 0; y * cell < size.height; y++)
		for (int x = 0; x * cell < size.width; x++) {
			if ((x + y) % 2) CGContextSetRGBFillColor(c, 0.1, 0.3, 0.8, 1); else CGContextSetRGBFillColor(c, 1, 0.85, 0.2, 1);
			CGContextFillRect(c, CGRectMake(x * cell, y * cell, cell, cell));
		}
	UIImage *img = UIGraphicsGetImageFromCurrentImageContext();
	UIGraphicsEndImageContext();
	return img;
}

@interface ScrollVC : UIViewController <UISearchBarDelegate, UIScrollViewDelegate, UIPickerViewDataSource, UIPickerViewDelegate, UITableViewDataSource, UITableViewDelegate>
@property (nonatomic, strong) NSArray<UIView *> *pages;
@property (nonatomic, strong) UISearchBar *search;
@property (nonatomic, strong) UIScrollView *pager, *zoomer;
@property (nonatomic, strong) UIImageView *zoomImage;
@property (nonatomic, strong) UIPickerView *picker;
@property (nonatomic, strong) UIDatePicker *datePicker;
@property (nonatomic, strong) UITableView *table;
@property (nonatomic, strong) NSMutableArray *rows;
@property (nonatomic) int zooms;
@end

@implementation ScrollVC
- (UIView *)page:(NSInteger)i
{
	UIView *p = [[UIView alloc] initWithFrame:self.view.bounds];
	p.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
	p.backgroundColor = [UIColor whiteColor];
	p.hidden = i != 0;
	[self.view addSubview:p];
	return p;
}
- (UIButton *)button:(NSString *)t frame:(CGRect)f action:(SEL)a in:(UIView *)v
{
	UIButton *b = [UIButton buttonWithType:UIButtonTypeSystem];
	[b setTitle:t forState:UIControlStateNormal];
	b.frame = f;
	b.backgroundColor = [UIColor systemGray5Color];
	[b addTarget:self action:a forControlEvents:UIControlEventTouchUpInside];
	[v addSubview:b];
	return b;
}
- (void)viewDidLoad
{
	[super viewDidLoad];
	self.view.backgroundColor = [UIColor whiteColor];
	UIView *p0 = [self page:0], *p1 = [self page:1], *p2 = [self page:2];
	self.pages = @[p0, p1, p2];

	// --- page 0: search, paging, zoom
	self.search = [[UISearchBar alloc] initWithFrame:CGRectMake(0, 54, 393, 56)];
	self.search.delegate = self;
	self.search.placeholder = @"Search fruit";
	[p0 addSubview:self.search];
	self.pager = [[UIScrollView alloc] initWithFrame:CGRectMake(0, 120, 393, 120)];
	self.pager.pagingEnabled = YES;
	self.pager.delegate = self;
	self.pager.contentSize = CGSizeMake(393 * 3, 120);
	NSArray *colors = @[[UIColor systemRedColor], [UIColor systemGreenColor], [UIColor systemBlueColor]];
	for (int i = 0; i < 3; i++) {
		UILabel *l = [[UILabel alloc] initWithFrame:CGRectMake(393 * i, 0, 393, 120)];
		l.backgroundColor = colors[i];
		l.textColor = [UIColor whiteColor];
		l.textAlignment = NSTextAlignmentCenter;
		l.font = [UIFont boldSystemFontOfSize:28];
		l.text = [NSString stringWithFormat:@"Page %d", i + 1];
		[self.pager addSubview:l];
	}
	[p0 addSubview:self.pager];
	self.zoomer = [[UIScrollView alloc] initWithFrame:CGRectMake(0, 260, 393, 200)];
	self.zoomer.delegate = self;
	self.zoomer.minimumZoomScale = 1;
	self.zoomer.maximumZoomScale = 4;
	self.zoomImage = [[UIImageView alloc] initWithImage:Checker(CGSizeMake(393, 200), 20)];
	[self.zoomer addSubview:self.zoomImage];
	self.zoomer.contentSize = self.zoomImage.bounds.size;
	[p0 addSubview:self.zoomer];
	[self button:@"Zoom2" frame:CGRectMake(20, 470, 100, 36) action:@selector(zoom2:) in:p0];
	[self button:@"Rect" frame:CGRectMake(140, 470, 100, 36) action:@selector(zoomRect:) in:p0];

	// --- page 1: pickers
	self.picker = [[UIPickerView alloc] initWithFrame:CGRectMake(0, 60, 393, 216)];
	self.picker.dataSource = self;
	self.picker.delegate = self;
	[p1 addSubview:self.picker];
	self.datePicker = [[UIDatePicker alloc] initWithFrame:CGRectMake(0, 300, 393, 216)];
	self.datePicker.datePickerMode = UIDatePickerModeDate;
	self.datePicker.preferredDatePickerStyle = UIDatePickerStyleWheels;
	NSDateComponents *dc = [NSDateComponents new];
	dc.year = 2026; dc.month = 3; dc.day = 15; dc.hour = 12; dc.minute = 0;
	self.datePicker.date = [[NSCalendar currentCalendar] dateFromComponents:dc];
	[self.datePicker addTarget:self action:@selector(dateChanged:) forControlEvents:UIControlEventValueChanged];
	[p1 addSubview:self.datePicker];
	[self button:@"Time" frame:CGRectMake(20, 530, 100, 36) action:@selector(timeMode:) in:p1];

	// --- page 2: full-screen table with a refresh control
	self.rows = [NSMutableArray array];
	for (int i = 0; i < 30; i++) [self.rows addObject:[NSString stringWithFormat:@"Row %d", i]];
	self.table = [[UITableView alloc] initWithFrame:p2.bounds style:UITableViewStylePlain];
	self.table.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
	self.table.dataSource = self;
	self.table.delegate = self;
	UIRefreshControl *rc = [UIRefreshControl new];
	[rc addTarget:self action:@selector(refresh:) forControlEvents:UIControlEventValueChanged];
	self.table.refreshControl = rc;
	[p2 addSubview:self.table];
	[self button:@"Jump" frame:CGRectMake(20, 730, 100, 36) action:@selector(jump:) in:p2];

	UISegmentedControl *seg = [[UISegmentedControl alloc] initWithItems:@[@"Scroll", @"Pickers", @"Refresh"]];
	seg.frame = CGRectMake(20, 778, 353, 32);
	seg.selectedSegmentIndex = 0;
	[seg addTarget:self action:@selector(pageChanged:) forControlEvents:UIControlEventValueChanged];
	[self.view addSubview:seg];
}
- (void)viewDidAppear:(BOOL)a
{
	[super viewDidAppear:a];
	say(@"READY screen=%@ safe=%@ search=%@", R([UIScreen mainScreen].bounds), I(self.view.safeAreaInsets), R(self.search.frame));
}
- (void)pageChanged:(UISegmentedControl *)s
{
	for (NSUInteger i = 0; i < 3; i++) self.pages[i].hidden = (NSInteger)i != s.selectedSegmentIndex;
	[self.view layoutIfNeeded];
	if (s.selectedSegmentIndex == 2) {
		UITableViewCell *c = [self.table cellForRowAtIndexPath:[NSIndexPath indexPathForRow:0 inSection:0]];
		say(@"TABLE adjusted=%@ offset=%.0f row0=%@", I(self.table.adjustedContentInset), self.table.contentOffset.y,
		    R([c convertRect:c.bounds toView:(NSView *)self.view]));
	}
	if (s.selectedSegmentIndex == 1) say(@"PICK initial %ld %ld date=%@", (long)[self.picker selectedRowInComponent:0], (long)[self.picker selectedRowInComponent:1], [self fmt:self.datePicker.date]);
}
// --- search
- (void)searchBarTextDidBeginEditing:(UISearchBar *)b { say(@"SEARCH begin"); [b setShowsCancelButton:YES animated:YES]; }
- (void)searchBar:(UISearchBar *)b textDidChange:(NSString *)t { say(@"SEARCH text \"%@\"", t); }
- (void)searchBarSearchButtonClicked:(UISearchBar *)b { say(@"SEARCH button text=%@", b.text); }
- (void)searchBarCancelButtonClicked:(UISearchBar *)b { say(@"SEARCH cancel"); b.text = @""; [b setShowsCancelButton:NO animated:YES]; [b resignFirstResponder]; }
// --- scroll / zoom delegate
- (void)scrollViewDidEndDecelerating:(UIScrollView *)sv
{
	if (sv == self.pager) say(@"PAGE %.0f offset=%.0f", sv.contentOffset.x / 393, sv.contentOffset.x);
	if (sv == self.table) say(@"TABLE settled offset=%.0f", sv.contentOffset.y);
}
- (void)scrollViewDidEndScrollingAnimation:(UIScrollView *)sv { if (sv == self.table) say(@"TABLE animated offset=%.0f", sv.contentOffset.y); }
- (UIView *)viewForZoomingInScrollView:(UIScrollView *)sv { return sv == self.zoomer ? self.zoomImage : nil; }
- (void)scrollViewDidZoom:(UIScrollView *)sv { self.zooms++; }
- (void)scrollViewDidEndZooming:(UIScrollView *)sv withView:(UIView *)v atScale:(CGFloat)scale
{
	say(@"ZOOM end scale=%.2f image=%@ bounds=%@ content=%.0fx%.0f offset=%.0f,%.0f didZoom=%d", scale, R(v.frame), R(v.bounds),
	    sv.contentSize.width, sv.contentSize.height, sv.contentOffset.x, sv.contentOffset.y, self.zooms);
}
- (void)zoom2:(id)s { [self.zoomer setZoomScale:2 animated:YES]; }
- (void)zoomRect:(id)s { [self.zoomer zoomToRect:CGRectMake(0, 0, 98, 50) animated:NO]; }
// --- pickers
- (NSInteger)numberOfComponentsInPickerView:(UIPickerView *)p { return 2; }
- (NSInteger)pickerView:(UIPickerView *)p numberOfRowsInComponent:(NSInteger)c { return c == 0 ? 10 : 21; }
- (NSString *)pickerView:(UIPickerView *)p titleForRow:(NSInteger)r forComponent:(NSInteger)c
{
	NSArray *f = @[@"Apple", @"Banana", @"Cherry", @"Date", @"Elder", @"Fig", @"Grape", @"Honeydew", @"Kiwi", @"Lemon"];
	return c == 0 ? f[r] : [NSString stringWithFormat:@"%ld", (long)r];
}
- (void)pickerView:(UIPickerView *)p didSelectRow:(NSInteger)r inComponent:(NSInteger)c
{
	say(@"PICK %ld component %ld (%@)", (long)r, (long)c, [self pickerView:p titleForRow:r forComponent:c]);
}
- (NSString *)fmt:(NSDate *)d
{
	NSDateFormatter *f = [NSDateFormatter new];
	f.dateFormat = self.datePicker.datePickerMode == UIDatePickerModeTime ? @"HH:mm" : @"yyyy-MM-dd";
	return [f stringFromDate:d];
}
- (void)dateChanged:(UIDatePicker *)d { say(@"DATE %@", [self fmt:d.date]); }
- (void)timeMode:(id)s { self.datePicker.datePickerMode = UIDatePickerModeTime; say(@"DATE mode time %@", [self fmt:self.datePicker.date]); }
// --- table + refresh
- (NSInteger)tableView:(UITableView *)t numberOfRowsInSection:(NSInteger)s { return self.rows.count; }
- (UITableViewCell *)tableView:(UITableView *)t cellForRowAtIndexPath:(NSIndexPath *)p
{
	UITableViewCell *c = [t dequeueReusableCellWithIdentifier:@"c"] ?: [[UITableViewCell alloc] initWithStyle:UITableViewCellStyleDefault reuseIdentifier:@"c"];
	c.textLabel.text = self.rows[p.row];
	return c;
}
- (void)refresh:(UIRefreshControl *)rc
{
	say(@"REFRESH begin refreshing=%d offset=%.0f", rc.refreshing, self.table.contentOffset.y);
	[NSTimer scheduledTimerWithTimeInterval:1.0 repeats:NO block:^(NSTimer *t) {
		[self.rows insertObject:@"New row" atIndex:0];
		[self.table reloadData];
		[rc endRefreshing];
		say(@"REFRESH end rows=%lu refreshing=%d", (unsigned long)self.rows.count, rc.refreshing);
	}];
}
- (void)jump:(id)s { [self.table setContentOffset:CGPointMake(0, 500) animated:YES]; }
@end

@interface AppDelegate : UIResponder <UIApplicationDelegate>
@property (nonatomic, strong) UIWindow *window;
@end
@implementation AppDelegate
- (BOOL)application:(UIApplication *)app didFinishLaunchingWithOptions:(NSDictionary *)o
{
	self.window = [[UIWindow alloc] initWithFrame:[UIScreen mainScreen].bounds];
	self.window.rootViewController = [ScrollVC new];
	[self.window makeKeyAndVisible];
	return YES;
}
@end

int main(int argc, char *argv[]) { @autoreleasepool { return UIApplicationMain(argc, argv, nil, @"AppDelegate"); } }
