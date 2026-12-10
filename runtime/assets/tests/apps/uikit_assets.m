// uikit_assets.m - UIKit test app for asset-catalog lookups under Darling.
// UIImage imageNamed: / UIColor colorNamed: with PROBE output; guarded by respondsToSelector.
#import <UIKit/UIKit.h>
#include <objc/runtime.h>
#include <stdio.h>
#include <stdlib.h>

#import <CoreGraphics/CoreGraphics.h>

// Darling's UIKit has no UIImageView: draw the UIImage's CGImage ourselves (aspect-fit by point size).
@interface MBImageView : UIView
@property (nonatomic, strong) UIImage *image;
@end
@implementation MBImageView
- (void)drawRect:(CGRect)r {
  CGContextRef ctx = UIGraphicsGetCurrentContext();
  if (!ctx || !self.image.CGImage) return;
  CGRect b = self.bounds; CGSize s = self.image.size;
  CGFloat k = MIN(b.size.width / s.width, b.size.height / s.height); if (k > 1) k = 1;
  CGRect d = CGRectMake(b.origin.x + (b.size.width - s.width * k) / 2, b.origin.y + (b.size.height - s.height * k) / 2, s.width * k, s.height * k);
  CGContextSaveGState(ctx);
  if ([self respondsToSelector:@selector(isFlipped)] && [(id)self isFlipped]) {
    CGContextTranslateCTM(ctx, 0, d.origin.y * 2 + d.size.height); CGContextScaleCTM(ctx, 1, -1);
  }
  CGContextDrawImage(ctx, d, self.image.CGImage);
  CGContextRestoreGState(ctx);
}
@end

@interface AssetsDelegate : UIResponder <UIApplicationDelegate>
@property (nonatomic, strong) UIWindow *window;
@end

static UIImage *probeImage(NSString *n) {
  if (![UIImage respondsToSelector:@selector(imageNamed:)]) { printf("PROBE UIImage imageNamed:%s -> unsupported (no selector)\n", n.UTF8String); return nil; }
  UIImage *i = [UIImage performSelector:@selector(imageNamed:) withObject:n];
  if (i) printf("PROBE UIImage imageNamed:%s -> found size=%.0fx%.0f scale=%.0f\n", n.UTF8String, i.size.width, i.size.height, i.scale);
  else printf("PROBE UIImage imageNamed:%s -> nil\n", n.UTF8String);
  return i;
}
static UIColor *probeColor(NSString *n) {
  if (![UIColor respondsToSelector:@selector(colorNamed:)]) { printf("PROBE UIColor colorNamed:%s -> unsupported (no selector)\n", n.UTF8String); return nil; }
  UIColor *c = [UIColor performSelector:@selector(colorNamed:) withObject:n];
  CGFloat r = 0, g = 0, b = 0, a = 0;
  if (c) { [c getRed:&r green:&g blue:&b alpha:&a]; printf("PROBE UIColor colorNamed:%s -> %.3f %.3f %.3f %.3f\n", n.UTF8String, r, g, b, a); }
  else printf("PROBE UIColor colorNamed:%s -> nil\n", n.UTF8String);
  return c;
}

@implementation AssetsDelegate
- (BOOL)application:(UIApplication *)app didFinishLaunchingWithOptions:(NSDictionary *)opts {
  printf("PROBE respondsTo +[UIImage imageNamed:]=%d +[UIColor colorNamed:]=%d\n",
         [UIImage respondsToSelector:@selector(imageNamed:)], [UIColor respondsToSelector:@selector(colorNamed:)]);
  UIWindow *window = [[UIWindow alloc] initWithFrame:CGRectMake(0, 0, 390, 560)];
  window.backgroundColor = [UIColor whiteColor];
  UIViewController *vc = [[UIViewController alloc] init];
  UILabel *title = [[UILabel alloc] initWithFrame:CGRectMake(20, 16, 350, 30)];
  title.text = [NSString stringWithFormat:@"UIKit assets (%s)", getenv("MACBOX_APPEARANCE") ?: "default"];
  [vc.view addSubview:title];
  NSArray *imgs = @[@"Logo", @"Badge", @"Device", @"Glyph"];
  for (NSUInteger k = 0; k < imgs.count; k++) {
    UIImage *im = probeImage(imgs[k]);
    UIView *v;
    if (im) { MBImageView *iv = [[MBImageView alloc] init]; iv.image = im; v = iv; }
    else { v = [[UIView alloc] init]; v.backgroundColor = [UIColor colorWithWhite:0.85 alpha:1]; }
    v.frame = CGRectMake(20 + 90 * k, 60, 80, 80);
    [vc.view addSubview:v];
    UILabel *l = [[UILabel alloc] initWithFrame:CGRectMake(20 + 90 * k, 145, 85, 20)];
    l.text = im ? imgs[k] : [imgs[k] stringByAppendingString:@"?"]; l.font = [UIFont systemFontOfSize:12];
    [vc.view addSubview:l];
  }
  NSArray *cols = @[@"BrandColor", @"WideColor", @"InkColor"];
  for (NSUInteger k = 0; k < cols.count; k++) {
    UIColor *c = probeColor(cols[k]);
    UIView *v = [[UIView alloc] initWithFrame:CGRectMake(20 + 120 * k, 190, 110, 80)];
    v.backgroundColor = c ?: [UIColor colorWithWhite:0.85 alpha:1];
    [vc.view addSubview:v];
    UILabel *l = [[UILabel alloc] initWithFrame:CGRectMake(20 + 120 * k, 275, 115, 20)];
    l.text = c ? cols[k] : [cols[k] stringByAppendingString:@"?"]; l.font = [UIFont systemFontOfSize:12];
    [vc.view addSubview:l];
  }
  window.rootViewController = vc;
  self.window = window;
  [window makeKeyAndVisible];
  puts("uikit_assets: launched");
  [NSTimer scheduledTimerWithTimeInterval:120 target:self selector:@selector(finish:) userInfo:nil repeats:NO];
  return YES;
}
- (void)finish:(NSTimer *)t { exit(0); }
@end

int main(int argc, char *argv[]) { setbuf(stdout, NULL); return UIApplicationMain(argc, argv, nil, @"AssetsDelegate"); }
