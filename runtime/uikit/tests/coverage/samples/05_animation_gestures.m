// Typical UIKit sample (written for the coverage survey): gestures and animations.
#import <UIKit/UIKit.h>
@interface CardViewController : UIViewController
@property (nonatomic, strong) UIView *card;
@property (nonatomic, strong) UILabel *caption;
@end
@implementation CardViewController
- (void)viewDidLoad {
    [super viewDidLoad];
    self.view.backgroundColor = [UIColor systemGroupedBackgroundColor];
    self.card = [[UIView alloc] initWithFrame:CGRectMake(40, 120, 300, 200)];
    self.card.backgroundColor = [UIColor systemBlueColor];
    self.card.layer.cornerRadius = 16;
    self.card.layer.shadowOpacity = 0.3;
    self.card.layer.shadowRadius = 10;
    [self.view addSubview:self.card];
    self.caption = [[UILabel alloc] init];
    self.caption.font = [UIFont preferredFontForTextStyle:UIFontTextStyleHeadline];
    self.caption.adjustsFontForContentSizeCategory = YES;
    self.caption.numberOfLines = 0;
    self.caption.text = @"Drag the card";
    [self.caption sizeToFit];
    [self.view addSubview:self.caption];
    UITapGestureRecognizer *tap = [[UITapGestureRecognizer alloc] initWithTarget:self action:@selector(tapped:)];
    tap.numberOfTapsRequired = 2;
    [self.card addGestureRecognizer:tap];
    UIPanGestureRecognizer *pan = [[UIPanGestureRecognizer alloc] initWithTarget:self action:@selector(panned:)];
    [self.card addGestureRecognizer:pan];
    UISwipeGestureRecognizer *swipe = [[UISwipeGestureRecognizer alloc] initWithTarget:self action:@selector(swiped:)];
    swipe.direction = UISwipeGestureRecognizerDirectionLeft;
    [self.view addGestureRecognizer:swipe];
}
- (void)viewDidLayoutSubviews {
    [super viewDidLayoutSubviews];
    self.caption.center = CGPointMake(CGRectGetMidX(self.view.bounds), CGRectGetMaxY(self.view.safeAreaLayoutGuide.layoutFrame) - 40);
}
- (void)tapped:(UITapGestureRecognizer *)g {
    [UIView animateWithDuration:0.3 animations:^{
        self.card.transform = CGAffineTransformIsIdentity(self.card.transform) ? CGAffineTransformMakeScale(1.2, 1.2) : CGAffineTransformIdentity;
    }];
}
- (void)panned:(UIPanGestureRecognizer *)g {
    CGPoint t = [g translationInView:self.view];
    self.card.center = CGPointMake(self.card.center.x + t.x, self.card.center.y + t.y);
    [g setTranslation:CGPointZero inView:self.view];
    if (g.state == UIGestureRecognizerStateEnded) {
        CGPoint v = [g velocityInView:self.view];
        [UIView animateWithDuration:0.5 delay:0 usingSpringWithDamping:0.7 initialSpringVelocity:hypot(v.x, v.y) / 1000
                            options:UIViewAnimationOptionCurveEaseOut animations:^{ self.card.center = self.view.center; } completion:nil];
    }
}
- (void)swiped:(UISwipeGestureRecognizer *)g {
    UIImpactFeedbackGenerator *haptic = [[UIImpactFeedbackGenerator alloc] initWithStyle:UIImpactFeedbackStyleMedium];
    [haptic impactOccurred];
    [self dismissViewControllerAnimated:YES completion:nil];
}
@end
