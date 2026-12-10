// uikit_controls.m - UIAlertController presentation and the standard controls (plain UIKit source).
//
// Window content coordinates (no navigation bar):
//   "Delete item" button  20, 20 350x44  -> alert "Delete item?" (Cancel / Delete, destructive)
//   "Ask name" button     20, 74 350x44  -> alert with a text field (Cancel / OK)
//   "Share" button        20,128 350x44  -> action sheet (Copy / Mail / Cancel)
//   UISwitch              20,200
//   UISlider              20,260 350 wide (0..1, starts 0.5)
//   UISegmentedControl    20,320 350x32 (One / Two / Three)
//   UIStepper             20,380
//   UIActivityIndicatorView (animating) 140,380; UIProgressView 20,440 350 wide at 0.6
// Logs "ALERT ...", "SWITCH on|off", "SLIDER v", "SEGMENT i", "STEPPER v", "LIFE alert ...".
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

@interface ControlsVC : UIViewController
@end

@implementation ControlsVC
- (UIButton *)button:(NSString *)t y:(CGFloat)y action:(SEL)a
{
	UIButton *b = [UIButton buttonWithType:UIButtonTypeSystem];
	[b setTitle:t forState:UIControlStateNormal];
	b.titleLabel.font = [UIFont systemFontOfSize:17];
	b.backgroundColor = [UIColor colorWithWhite:0.93 alpha:1];
	b.frame = CGRectMake(20, y, 350, 44);
	[b addTarget:self action:a forControlEvents:UIControlEventTouchUpInside];
	[self.view addSubview:b];
	return b;
}
- (void)viewDidLoad
{
	[super viewDidLoad];
	self.view.backgroundColor = [UIColor whiteColor];
	[self button:@"Delete item" y:20 action:@selector(deleteAlert:)];
	[self button:@"Ask name" y:74 action:@selector(nameAlert:)];
	[self button:@"Share" y:128 action:@selector(sheet:)];
	UISwitch *sw = [[UISwitch alloc] initWithFrame:CGRectMake(20, 200, 0, 0)];
	[sw addTarget:self action:@selector(switched:) forControlEvents:UIControlEventValueChanged];
	[self.view addSubview:sw];
	UISlider *sl = [[UISlider alloc] initWithFrame:CGRectMake(20, 260, 350, 31)];
	sl.value = 0.5;
	[sl addTarget:self action:@selector(slid:) forControlEvents:UIControlEventValueChanged];
	[self.view addSubview:sl];
	UISegmentedControl *seg = [[UISegmentedControl alloc] initWithItems:@[@"One", @"Two", @"Three"]];
	seg.frame = CGRectMake(20, 320, 350, 32);
	seg.selectedSegmentIndex = 0;
	[seg addTarget:self action:@selector(segmented:) forControlEvents:UIControlEventValueChanged];
	[self.view addSubview:seg];
	UIStepper *st = [[UIStepper alloc] initWithFrame:CGRectMake(20, 380, 0, 0)];
	[st addTarget:self action:@selector(stepped:) forControlEvents:UIControlEventValueChanged];
	[self.view addSubview:st];
	UIActivityIndicatorView *spin = [[UIActivityIndicatorView alloc] initWithActivityIndicatorStyle:UIActivityIndicatorViewStyleLarge];
	spin.frame = CGRectMake(140, 377, 37, 37);
	[spin startAnimating];
	[self.view addSubview:spin];
	UIProgressView *pv = [[UIProgressView alloc] initWithProgressViewStyle:UIProgressViewStyleDefault];
	pv.frame = CGRectMake(20, 440, 350, 4);
	pv.progress = 0.6;
	[self.view addSubview:pv];
	say(@"SIZES switch %.0fx%.0f stepper %.0fx%.0f", sw.frame.size.width, sw.frame.size.height, st.frame.size.width, st.frame.size.height);
}
- (void)viewDidAppear:(BOOL)a { [super viewDidAppear:a]; say(@"LIFE root viewDidAppear"); }
- (void)deleteAlert:(id)s
{
	UIAlertController *a = [UIAlertController alertControllerWithTitle:@"Delete item?" message:@"This cannot be undone." preferredStyle:UIAlertControllerStyleAlert];
	[a addAction:[UIAlertAction actionWithTitle:@"Cancel" style:UIAlertActionStyleCancel handler:^(UIAlertAction *x) { say(@"ALERT cancel"); }]];
	[a addAction:[UIAlertAction actionWithTitle:@"Delete" style:UIAlertActionStyleDestructive handler:^(UIAlertAction *x) { say(@"ALERT delete presented=%d", self.presentedViewController != nil); }]];
	[self presentViewController:a animated:YES completion:^{ say(@"ALERT shown presented=%@", NSStringFromClass([self.presentedViewController class])); }];
}
- (void)nameAlert:(id)s
{
	UIAlertController *a = [UIAlertController alertControllerWithTitle:@"Your name" message:nil preferredStyle:UIAlertControllerStyleAlert];
	[a addTextFieldWithConfigurationHandler:^(UITextField *tf) { tf.placeholder = @"Name"; }];
	__weak UIAlertController *wa = a;
	[a addAction:[UIAlertAction actionWithTitle:@"Cancel" style:UIAlertActionStyleCancel handler:nil]];
	[a addAction:[UIAlertAction actionWithTitle:@"OK" style:UIAlertActionStyleDefault handler:^(UIAlertAction *x) { say(@"ALERT name %@", wa.textFields.firstObject.text); }]];
	[self presentViewController:a animated:YES completion:nil];
}
- (void)sheet:(id)s
{
	UIAlertController *a = [UIAlertController alertControllerWithTitle:nil message:@"Share this item" preferredStyle:UIAlertControllerStyleActionSheet];
	for (NSString *t in @[@"Copy", @"Mail"])
		[a addAction:[UIAlertAction actionWithTitle:t style:UIAlertActionStyleDefault handler:^(UIAlertAction *x) { say(@"ALERT sheet %@", x.title); }]];
	[a addAction:[UIAlertAction actionWithTitle:@"Cancel" style:UIAlertActionStyleCancel handler:^(UIAlertAction *x) { say(@"ALERT sheet cancel"); }]];
	[self presentViewController:a animated:YES completion:nil];
}
- (void)switched:(UISwitch *)s { say(@"SWITCH %@", s.isOn ? @"on" : @"off"); }
- (void)slid:(UISlider *)s { say(@"SLIDER %.2f", s.value); }
- (void)segmented:(UISegmentedControl *)s { say(@"SEGMENT %ld %@", (long)s.selectedSegmentIndex, [s titleForSegmentAtIndex:s.selectedSegmentIndex]); }
- (void)stepped:(UIStepper *)s { say(@"STEPPER %.0f", s.value); }
@end

@interface AppDelegate : UIResponder <UIApplicationDelegate>
@property (nonatomic, strong) UIWindow *window;
@end
@implementation AppDelegate
- (BOOL)application:(UIApplication *)app didFinishLaunchingWithOptions:(NSDictionary *)opts
{
	self.window = [[UIWindow alloc] initWithFrame:[[UIScreen mainScreen] bounds]];
	self.window.rootViewController = [ControlsVC new];
	[self.window makeKeyAndVisible];
	say(@"READY");
	return YES;
}
@end

int main(int argc, char *argv[])
{
	@autoreleasepool { return UIApplicationMain(argc, argv, nil, @"AppDelegate"); }
}
