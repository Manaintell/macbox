// uikit_layout.m - Auto Layout test app: layout anchors, multipliers, safe area and margins guides,
// intrinsic content size with hugging, and UIStackView (plain UIKit source, no frames set by hand).
//
// Every view below has translatesAutoresizingMaskIntoConstraints = NO. After each layout the app
// logs "FRAME <name> x y w h" (in the root view) from -viewDidLayoutSubviews; tests check the
// relations. A "Grow" button changes a constraint's constant inside an animation block.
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

@interface LayoutVC : UIViewController
@property (nonatomic, strong) NSMutableDictionary<NSString *, UIView *> *named;
@property (nonatomic, strong) NSLayoutConstraint *halfHeight;
@property (nonatomic) int passes;
@end

@implementation LayoutVC
- (id)add:(UIView *)v name:(NSString *)n to:(UIView *)parent
{
	v.translatesAutoresizingMaskIntoConstraints = NO;
	if (parent) [parent addSubview:v];
	self.named[n] = v;
	return v;
}
- (UILabel *)label:(NSString *)t color:(UIColor *)c
{
	UILabel *l = [UILabel new];
	l.text = t;
	l.backgroundColor = c;
	l.textAlignment = NSTextAlignmentCenter;
	return l;
}
- (void)viewDidLoad
{
	[super viewDidLoad];
	self.named = [NSMutableDictionary dictionary];
	UIView *v = self.view;
	v.backgroundColor = [UIColor whiteColor];
	UILayoutGuide *safe = v.safeAreaLayoutGuide, *margins = v.layoutMarginsGuide;

	UILabel *header = [self add:[UILabel new] name:@"header" to:v];
	header.text = @"Auto Layout";
	header.font = [UIFont boldSystemFontOfSize:24];
	UIButton *button = [self add:[UIButton buttonWithType:UIButtonTypeSystem] name:@"button" to:v];
	[button setTitle:@"Grow" forState:UIControlStateNormal];
	button.backgroundColor = [UIColor colorWithWhite:0.9 alpha:1];
	[button addTarget:self action:@selector(grow:) forControlEvents:UIControlEventTouchUpInside];
	UIView *half = [self add:[UIView new] name:@"half" to:v];
	half.backgroundColor = [UIColor systemRedColor];
	UIView *square = [self add:[UIView new] name:@"square" to:v];
	square.backgroundColor = [UIColor systemBlueColor];

	UIStackView *row = [self add:[[UIStackView alloc] initWithArrangedSubviews:@[
		[self label:@"One" color:[UIColor systemYellowColor]],
		[self label:@"Two" color:[UIColor systemOrangeColor]],
		[self label:@"Three" color:[UIColor systemGreenColor]]]] name:@"row" to:v];
	row.axis = UILayoutConstraintAxisHorizontal;
	row.distribution = UIStackViewDistributionFillEqually;
	row.spacing = 10;
	for (NSUInteger i = 0; i < 3; i++) self.named[[NSString stringWithFormat:@"row%lu", (unsigned long)i]] = row.arrangedSubviews[i];

	UIStackView *column = [self add:[UIStackView new] name:@"column" to:v];
	column.axis = UILayoutConstraintAxisVertical;
	column.alignment = UIStackViewAlignmentLeading;
	column.spacing = 8;
	NSArray *words = @[@"Short", @"A longer line of text", @"Mid size"];
	for (NSUInteger i = 0; i < 3; i++) {
		UILabel *l = [self label:words[i] color:[UIColor colorWithWhite:0.9 alpha:1]];
		[column addArrangedSubview:l];
		self.named[[NSString stringWithFormat:@"col%lu", (unsigned long)i]] = l;
	}

	UIStackView *form = [self add:[UIStackView new] name:@"form" to:v];
	form.axis = UILayoutConstraintAxisHorizontal;
	form.spacing = 8;
	form.alignment = UIStackViewAlignmentCenter;
	UILabel *nameLabel = [self label:@"Name:" color:nil];
	[nameLabel setContentHuggingPriority:251 forAxis:UILayoutConstraintAxisHorizontal];
	UITextField *field = [UITextField new];
	field.borderStyle = UITextBorderStyleRoundedRect;
	field.placeholder = @"stretches";
	[form addArrangedSubview:nameLabel];
	[form addArrangedSubview:field];
	self.named[@"formLabel"] = nameLabel;
	self.named[@"formField"] = field;

	self.halfHeight = [half.heightAnchor constraintEqualToConstant:40];
	[NSLayoutConstraint activateConstraints:@[
		[header.topAnchor constraintEqualToAnchor:safe.topAnchor constant:20],
		[header.leadingAnchor constraintEqualToAnchor:margins.leadingAnchor],
		[header.trailingAnchor constraintEqualToAnchor:margins.trailingAnchor],
		[button.centerXAnchor constraintEqualToAnchor:v.centerXAnchor],
		[button.topAnchor constraintEqualToAnchor:header.bottomAnchor constant:20],
		[button.widthAnchor constraintEqualToConstant:200],
		[button.heightAnchor constraintEqualToConstant:50],
		[half.leadingAnchor constraintEqualToAnchor:v.leadingAnchor],
		[half.widthAnchor constraintEqualToAnchor:v.widthAnchor multiplier:0.5],
		self.halfHeight,
		[half.topAnchor constraintEqualToAnchor:button.bottomAnchor constant:20],
		[square.widthAnchor constraintEqualToAnchor:half.heightAnchor multiplier:2],
		[square.heightAnchor constraintEqualToAnchor:square.widthAnchor],
		[square.trailingAnchor constraintEqualToAnchor:v.trailingAnchor constant:-20],
		[square.centerYAnchor constraintEqualToAnchor:half.centerYAnchor],
		[row.leadingAnchor constraintEqualToAnchor:margins.leadingAnchor],
		[row.trailingAnchor constraintEqualToAnchor:margins.trailingAnchor],
		[row.topAnchor constraintEqualToAnchor:square.bottomAnchor constant:20],
		[row.heightAnchor constraintEqualToConstant:44],
		[column.leadingAnchor constraintEqualToAnchor:margins.leadingAnchor],
		[column.topAnchor constraintEqualToAnchor:row.bottomAnchor constant:20],
		[form.leadingAnchor constraintEqualToAnchor:margins.leadingAnchor],
		[form.trailingAnchor constraintEqualToAnchor:margins.trailingAnchor],
		[form.topAnchor constraintEqualToAnchor:column.bottomAnchor constant:20],
	]];
	// a visual-format constraint pair for a footer
	UIView *footer = [self add:[UIView new] name:@"footer" to:v];
	footer.backgroundColor = [UIColor systemPurpleColor];
	NSDictionary *views = @{@"footer": footer};
	[NSLayoutConstraint activateConstraints:[NSLayoutConstraint constraintsWithVisualFormat:@"H:|-30-[footer]-30-|" options:0 metrics:nil views:views]];
	[NSLayoutConstraint activateConstraints:[NSLayoutConstraint constraintsWithVisualFormat:@"V:[footer(24)]-20-|" options:0 metrics:nil views:views]];
}
- (void)viewDidLayoutSubviews
{
	[super viewDidLayoutSubviews];
	self.passes++;
	for (NSString *n in [[self.named allKeys] sortedArrayUsingSelector:@selector(compare:)]) {
		CGRect f = [self.view convertRect:self.named[n].bounds fromView:self.named[n]];
		say(@"FRAME %@ %.0f %.0f %.0f %.0f", n, f.origin.x, f.origin.y, f.size.width, f.size.height);
	}
	say(@"LAYOUT pass %d", self.passes);
}
- (void)grow:(id)sender
{
	say(@"ACTION grow");
	[UIView animateWithDuration:0.25 animations:^{
		self.halfHeight.constant = 80;
		[self.view layoutIfNeeded];
	}];
	say(@"AFTER grow half height %.0f square %.0f", self.named[@"half"].frame.size.height, self.named[@"square"].frame.size.width);
}
@end

@interface AppDelegate : UIResponder <UIApplicationDelegate>
@property (nonatomic, strong) UIWindow *window;
@end
@implementation AppDelegate
- (BOOL)application:(UIApplication *)app didFinishLaunchingWithOptions:(NSDictionary *)opts
{
	self.window = [[UIWindow alloc] initWithFrame:[[UIScreen mainScreen] bounds]];
	self.window.rootViewController = [LayoutVC new];
	[self.window makeKeyAndVisible];
	say(@"READY");
	return YES;
}
@end

int main(int argc, char *argv[])
{
	@autoreleasepool { return UIApplicationMain(argc, argv, nil, @"AppDelegate"); }
}
