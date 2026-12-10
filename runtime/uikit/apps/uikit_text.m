// uikit_text.m - UITextField / UITextView test app (plain UIKit source).
//
// A sign-up form (window content coordinates, origin top-left, no navigation bar):
//   name field     20, 60 350x34  roundedRect, placeholder "Name", clear button while editing,
//                                 delegate limits it to 20 characters
//   email field    20,110 350x34  roundedRect, placeholder "Email", keyboardType email
//   password field 20,160 350x34  roundedRect, placeholder "Password", secureTextEntry
//   notes view     20,220 350x120 UITextView
//   status label   20,360 350x30
// Return in "name" moves to "email" (becomeFirstResponder); Return in "password" resigns and
// submits. A UITapGestureRecognizer on the background ends editing (cancelsTouchesInView = NO, so
// taps on the fields still work). Every delegate call, keyboard notification and
// EditingChanged event is logged ("DELEGATE ...", "KEYBOARD ...", "CHANGED <field> <text>").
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

@interface FormVC : UIViewController <UITextFieldDelegate, UITextViewDelegate>
@property (nonatomic, strong) UITextField *name, *email, *password;
@property (nonatomic, strong) UITextView *notes;
@property (nonatomic, strong) UILabel *status;
@end

@implementation FormVC
- (NSString *)nameOf:(id)f { return f == self.name ? @"name" : f == self.email ? @"email" : f == self.password ? @"password" : @"notes"; }
- (UITextField *)field:(CGFloat)y placeholder:(NSString *)p
{
	UITextField *f = [[UITextField alloc] initWithFrame:CGRectMake(20, y, 350, 34)];
	f.borderStyle = UITextBorderStyleRoundedRect;
	f.placeholder = p;
	f.delegate = self;
	[f addTarget:self action:@selector(changed:) forControlEvents:UIControlEventEditingChanged];
	[self.view addSubview:f];
	return f;
}
- (void)viewDidLoad
{
	[super viewDidLoad];
	self.view.backgroundColor = [UIColor systemGroupedBackgroundColor];
	UILabel *title = [[UILabel alloc] initWithFrame:CGRectMake(20, 15, 350, 34)];
	title.text = @"Sign up";
	title.font = [UIFont boldSystemFontOfSize:28];
	[self.view addSubview:title];
	self.name = [self field:60 placeholder:@"Name"];
	self.name.clearButtonMode = UITextFieldViewModeWhileEditing;
	self.name.returnKeyType = UIReturnKeyNext;
	self.email = [self field:110 placeholder:@"Email"];
	self.email.keyboardType = UIKeyboardTypeEmailAddress;
	self.email.autocapitalizationType = UITextAutocapitalizationTypeNone;
	self.password = [self field:160 placeholder:@"Password"];
	self.password.secureTextEntry = YES;
	self.password.returnKeyType = UIReturnKeyDone;
	self.notes = [[UITextView alloc] initWithFrame:CGRectMake(20, 220, 350, 120)];
	self.notes.font = [UIFont systemFontOfSize:17];
	self.notes.delegate = self;
	[self.view addSubview:self.notes];
	self.status = [[UILabel alloc] initWithFrame:CGRectMake(20, 360, 350, 30)];
	self.status.text = @"not submitted";
	[self.view addSubview:self.status];
	UITapGestureRecognizer *tap = [[UITapGestureRecognizer alloc] initWithTarget:self action:@selector(background:)];
	tap.cancelsTouchesInView = NO;
	[self.view addGestureRecognizer:tap];
	NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
	[nc addObserver:self selector:@selector(kb:) name:UIKeyboardWillShowNotification object:nil];
	[nc addObserver:self selector:@selector(kb:) name:UIKeyboardWillHideNotification object:nil];
	[nc addObserver:self selector:@selector(textNote:) name:UITextFieldTextDidChangeNotification object:nil];
}
- (void)kb:(NSNotification *)n
{
	CGRect end = [n.userInfo[UIKeyboardFrameEndUserInfoKey] rectValue];
	say(@"KEYBOARD %@ end height %.0f", [n.name isEqual:UIKeyboardWillShowNotification] ? @"willShow" : @"willHide", end.size.height);
}
- (void)textNote:(NSNotification *)n { say(@"NOTIFY textDidChange %@", [self nameOf:n.object]); }
- (void)background:(UITapGestureRecognizer *)g { say(@"TAP background -> endEditing"); [self.view endEditing:YES]; }
- (void)changed:(UITextField *)f { say(@"CHANGED %@ %@", [self nameOf:f], f.text); }
- (BOOL)textFieldShouldBeginEditing:(UITextField *)f { say(@"DELEGATE shouldBegin %@", [self nameOf:f]); return YES; }
- (void)textFieldDidBeginEditing:(UITextField *)f { say(@"DELEGATE didBegin %@", [self nameOf:f]); }
- (void)textFieldDidEndEditing:(UITextField *)f { say(@"DELEGATE didEnd %@ \"%@\"", [self nameOf:f], f.text); }
- (BOOL)textField:(UITextField *)f shouldChangeCharactersInRange:(NSRange)r replacementString:(NSString *)s
{
	NSString *next = [f.text stringByReplacingCharactersInRange:r withString:s];
	if (f == self.name && next.length > 20) { say(@"DELEGATE refused %@ (over 20)", s); return NO; }
	return YES;
}
- (BOOL)textFieldShouldReturn:(UITextField *)f
{
	say(@"DELEGATE shouldReturn %@", [self nameOf:f]);
	if (f == self.name) [self.email becomeFirstResponder];
	else if (f == self.email) [self.password becomeFirstResponder];
	else {
		[f resignFirstResponder];
		self.status.text = [NSString stringWithFormat:@"Hi %@", self.name.text];
		say(@"SUBMIT name=%@ email=%@ pwlen=%lu", self.name.text, self.email.text, (unsigned long)self.password.text.length);
	}
	return YES;
}
- (void)textViewDidBeginEditing:(UITextView *)tv { say(@"DELEGATE didBegin notes"); }
- (void)textViewDidChange:(UITextView *)tv { say(@"CHANGED notes %@", [tv.text stringByReplacingOccurrencesOfString:@"\n" withString:@"|"]); }
- (void)textViewDidEndEditing:(UITextView *)tv { say(@"DELEGATE didEnd notes"); }
@end

@interface AppDelegate : UIResponder <UIApplicationDelegate>
@property (nonatomic, strong) UIWindow *window;
@end
@implementation AppDelegate
- (BOOL)application:(UIApplication *)app didFinishLaunchingWithOptions:(NSDictionary *)opts
{
	self.window = [[UIWindow alloc] initWithFrame:[[UIScreen mainScreen] bounds]];
	self.window.rootViewController = [FormVC new];
	[self.window makeKeyAndVisible];
	say(@"READY");
	return YES;
}
@end

int main(int argc, char *argv[])
{
	@autoreleasepool { return UIApplicationMain(argc, argv, nil, @"AppDelegate"); }
}
