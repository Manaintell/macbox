// MacboxUIKitInput.m - compiled INTO UIKit.framework by scripts/build_uikit.sh.
//
// Darling's clean-room UIKit (darlinghq/darling src/frameworks/UIKit, HEAD 0f49f030, Dec 2026)
// makes UIView an NSView subclass but gives UIControl no input path and UIButton no drawing:
// UIControl.m only implements target-action bookkeeping and -sendActionsForControlEvents:,
// and UIButton.m only stores titles/colors per state. These categories are the minimum that
// turns a pointer press (X11 -> Cocotron NSEvent -> NSView) into UIKit control events, and that
// paints a button's background and title. They add methods the classes do not define themselves
// (UIControl has no -mouseDown:/-mouseUp:, UIButton no -drawRect:), so no category overrides a
// method of its own class. Event semantics follow Apple's public UIControl.Event documentation:
// touchDown on press, touchUpInside / touchUpOutside on release depending on the release point.
// A real touch pipeline (UITouch / UIEvent / -touchesBegan:...) does not exist upstream yet; see
// runtime/ios/PLAN.md, section (c).
#import <UIKit/UIKit.h>
#import <AppKit/NSEvent.h>
#import <AppKit/NSGraphics.h>
#import <AppKit/NSFont.h>
#import <AppKit/NSColor.h>
#import <AppKit/NSStringDrawing.h>
#import <AppKit/NSAttributedString.h>
#import "UIKitPrivate.h" // -[UIColor nsColor]

@implementation UIControl (MacboxInput)

- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }

- (void)mouseDown:(NSEvent *)event
{
	if (![self isEnabled]) return;
	[self setHighlighted:YES];
	[self setNeedsDisplay:YES];
	[self sendActionsForControlEvents:UIControlEventTouchDown];
}

- (void)mouseUp:(NSEvent *)event
{
	if (![self isEnabled]) return;
	NSPoint p = [self convertPoint:[event locationInWindow] fromView:nil];
	BOOL inside = NSPointInRect(p, [self bounds]);
	[self setHighlighted:NO];
	[self setNeedsDisplay:YES];
	[self sendActionsForControlEvents:inside ? UIControlEventTouchUpInside : UIControlEventTouchUpOutside];
}

@end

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
