// Typical UIKit sample (written for the coverage survey): a login form with Auto Layout.
#import <UIKit/UIKit.h>
@interface LoginViewController : UIViewController <UITextFieldDelegate>
@property (nonatomic, strong) UITextField *email, *password;
@property (nonatomic, strong) UIActivityIndicatorView *spinner;
@end
@implementation LoginViewController
- (void)viewDidLoad {
    [super viewDidLoad];
    self.view.backgroundColor = [UIColor whiteColor];
    self.email = [[UITextField alloc] init];
    self.email.placeholder = @"Email";
    self.email.borderStyle = UITextBorderStyleRoundedRect;
    self.email.keyboardType = UIKeyboardTypeEmailAddress;
    self.email.autocapitalizationType = UITextAutocapitalizationTypeNone;
    self.email.returnKeyType = UIReturnKeyNext;
    self.email.delegate = self;
    self.password = [[UITextField alloc] init];
    self.password.placeholder = @"Password";
    self.password.secureTextEntry = YES;
    self.password.borderStyle = UITextBorderStyleRoundedRect;
    self.password.delegate = self;
    UIButton *login = [UIButton buttonWithType:UIButtonTypeSystem];
    [login setTitle:@"Sign in" forState:UIControlStateNormal];
    [login addTarget:self action:@selector(signIn:) forControlEvents:UIControlEventTouchUpInside];
    self.spinner = [[UIActivityIndicatorView alloc] initWithActivityIndicatorStyle:UIActivityIndicatorViewStyleMedium];
    self.spinner.hidesWhenStopped = YES;
    UIStackView *stack = [[UIStackView alloc] initWithArrangedSubviews:@[self.email, self.password, login, self.spinner]];
    stack.axis = UILayoutConstraintAxisVertical;
    stack.spacing = 12;
    stack.translatesAutoresizingMaskIntoConstraints = NO;
    [self.view addSubview:stack];
    UILayoutGuide *safe = self.view.safeAreaLayoutGuide;
    [NSLayoutConstraint activateConstraints:@[
        [stack.leadingAnchor constraintEqualToAnchor:safe.leadingAnchor constant:20],
        [stack.trailingAnchor constraintEqualToAnchor:safe.trailingAnchor constant:-20],
        [stack.centerYAnchor constraintEqualToAnchor:self.view.centerYAnchor],
        [self.email.heightAnchor constraintEqualToConstant:44],
    ]];
    [[NSNotificationCenter defaultCenter] addObserver:self selector:@selector(keyboardWillShow:) name:UIKeyboardWillShowNotification object:nil];
}
- (BOOL)textFieldShouldReturn:(UITextField *)textField {
    if (textField == self.email) [self.password becomeFirstResponder]; else [textField resignFirstResponder];
    return YES;
}
- (void)keyboardWillShow:(NSNotification *)n {
    CGRect frame = [n.userInfo[UIKeyboardFrameEndUserInfoKey] CGRectValue];
    self.additionalSafeAreaInsets = UIEdgeInsetsMake(0, 0, frame.size.height, 0);
}
- (void)signIn:(UIButton *)sender {
    [self.view endEditing:YES];
    [self.spinner startAnimating];
    sender.enabled = NO;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC), dispatch_get_main_queue(), ^{
        [self.spinner stopAnimating];
        sender.enabled = YES;
    });
}
@end
