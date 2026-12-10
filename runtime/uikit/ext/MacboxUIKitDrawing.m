// MacboxUIKitDrawing.m - compiled INTO UIKit.framework by runtime/uikit/build-uikit.sh.
//
// Darling's UIKit (HEAD 0f49f030) gives UIButton no -drawRect:, so a button is only its background
// colour. This category paints the background, the image and title for the current state, centred
// (image left of title), and the pressed state:
//   - custom buttons: title colour for the state (white by default), a dark overlay while pressed,
//     and, unless the app set titleLabel.font, the bold 22 pt title of the first macbox drawing;
//   - system buttons (UIButtonTypeSystem and the other non-custom types): the tint colour (system
//     blue) at 15 pt like UIKit, faded to 30% while pressed, grey when disabled.
// Input is in MacboxUIKitTouch.m. (Evolved from runtime/ios/uikit-ext/MacboxUIKitInput.m, whose
// direct UIControl -mouseDown:/-mouseUp: category is replaced by the UITouch pipeline.)
#import "MacboxUIKitInternal.h"
#import <UIKit/UIImageView.h>
#import <AppKit/NSGraphics.h>
#import "UIKitPrivate.h" // -[UIColor nsColor]

UIFont *MBButtonFont(UIButton *b); // MacboxUIKitView.m

@implementation UIButton (MacboxDrawing)

- (void)drawRect:(NSRect)rect
{
	CGContextRef c = UIGraphicsGetCurrentContext();
	NSRect b = [self bounds];
	BOOL system = [self buttonType] != UIButtonTypeCustom;
	CGFloat radius = MBDrawViewBackground(self, [self backgroundColor], b);
	if (!system && [self isHighlighted]) {
		if (radius > 0) MBFillRoundedRect(c, b, radius, [UIColor colorWithWhite:0 alpha:0.35]);
		else { MBSetFill(c, [UIColor colorWithWhite:0 alpha:0.35]); CGContextFillRect(c, b); }
	}
	UIControlState st = [self state];
	NSString *title = [self titleForState:st];
	UIImage *image = [self imageForState:st];
	UIColor *color = [self titleColorForState:st];
	if (color == nil) color = system ? MBTintColor(self) : [UIColor whiteColor];
	if (![self isEnabled]) color = system ? [UIColor colorWithWhite:0.6 alpha:1] : [color colorWithAlphaComponent:0.5];
	else if (system && [self isHighlighted]) color = [color colorWithAlphaComponent:0.3];
	UIFont *font = MBButtonFont(self);
	UIEdgeInsets in = [self contentEdgeInsets];
	CGRect content = UIEdgeInsetsInsetRect(b, in);
	CGSize ts = [title length] ? MBTextSize(title, font) : CGSizeZero;
	if (ts.width > content.size.width) { title = MBTruncate(title, font, content.size.width); ts = MBTextSize(title, font); }
	CGSize is = image ? [image size] : CGSizeZero;
	if (is.height > content.size.height && is.height > 0) { CGFloat k = content.size.height / is.height; is = CGSizeMake(is.width * k, is.height * k); }
	CGFloat gap = (ts.width > 0 && is.width > 0) ? 4 : 0;
	CGFloat total = is.width + gap + ts.width;
	CGFloat x = content.origin.x + floor((content.size.width - total) / 2);
	if (image) {
		CGRect ir = CGRectMake(x, content.origin.y + floor((content.size.height - is.height) / 2), is.width, is.height);
		if (system && [image renderingMode] != UIImageRenderingModeAlwaysOriginal) [[image imageWithTintColor:color] drawInRect:ir];
		else [image drawInRect:ir];
		x += is.width + gap;
	}
	if ([title length]) MBDrawText(title, font, color, CGPointMake(x, content.origin.y + floor((content.size.height - ts.height) / 2)));
}

@end
