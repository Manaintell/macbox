// MacboxUIKitDrawing.m - compiled INTO UIKit.framework by runtime/uikit/build-uikit.sh.
//
// Darling's UIKit (HEAD 0f49f030) gives UIButton no -drawRect:, so a button is only its background
// colour. This category paints the background, a highlight while a touch is inside, and the title
// for the current state (bold system font, title colour for the state, white by default).
// Input is in MacboxUIKitTouch.m. (Evolved from runtime/ios/uikit-ext/MacboxUIKitInput.m, whose
// direct UIControl -mouseDown:/-mouseUp: category is replaced by the UITouch pipeline.)
#import <UIKit/UIKit.h>
#import <AppKit/NSEvent.h>
#import <AppKit/NSGraphics.h>
#import <AppKit/NSFont.h>
#import <AppKit/NSColor.h>
#import <AppKit/NSStringDrawing.h>
#import <AppKit/NSAttributedString.h>
#import "UIKitPrivate.h" // -[UIColor nsColor]

@implementation UIButton (MacboxDrawing)

- (void)drawRect:(NSRect)rect
{
	NSRect b = [self bounds];
	UIColor *bg = [self backgroundColor];
	if (bg != nil) { [[bg nsColor] setFill]; NSRectFill(b); }
	if ([self isHighlighted]) { [[NSColor colorWithCalibratedWhite:0 alpha:0.35] setFill]; NSRectFillUsingOperation(b, NSCompositeSourceOver); }
	NSString *title = [self titleForState:[self state]];
	if (title == nil) return;
	UIColor *c = [self titleColorForState:[self state]];
	NSDictionary *attrs = @{ NSFontAttributeName: [NSFont boldSystemFontOfSize:22],
	                         NSForegroundColorAttributeName: c ? [c nsColor] : [NSColor whiteColor] };
	NSSize s = [title sizeWithAttributes:attrs];
	[title drawAtPoint:NSMakePoint(NSMidX(b) - s.width / 2, NSMidY(b) - s.height / 2) withAttributes:attrs];
}

@end
