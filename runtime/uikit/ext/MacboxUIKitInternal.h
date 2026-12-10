// MacboxUIKitInternal.h - declarations shared by the runtime/uikit/ext/*.m files that are compiled
// INTO UIKit.framework. Not installed: apps never see these.
#pragma once
#import <UIKit/UIKit.h>
#import <AppKit/NSWindow.h>
#import <AppKit/NSFont.h>
#import <AppKit/NSColor.h>
#import <AppKit/NSApplication.h>
#import <objc/runtime.h>
#import <objc/message.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

@class UILayoutGuide, UIGestureRecognizer;

// Per-view state the upstream UIView has no ivars for (one associated object per view).
@interface MBViewState : NSObject {
@public
	UIViewContentMode contentMode;
	UIColor *tintColor;
	UIEdgeInsets layoutMargins;
	BOOL marginsSet, opaque, exclusiveTouch;
	NSMutableArray *gestureRecognizers;
	NSMutableArray *constraints;     // constraints added to this view (addConstraint:)
	NSMutableArray *layoutGuides;    // addLayoutGuide:
	UILayoutGuide *safeAreaGuide, *marginsGuide;
	float hug[2], cr[2];             // [0] horizontal, [1] vertical
	BOOL hugSet[2], crSet[2];
	__weak UIViewController *owner;  // the controller whose view this is
}
@end
MBViewState *MBState(UIView *view);        // created on first use
MBViewState *MBStateIfAny(UIView *view);   // nil if never created

UIViewController *MBOwnerViewController(UIView *view);
void MBSetOwnerViewController(UIView *view, UIViewController *vc);
UIView *MBSuperUIView(NSView *view);       // superview if it is a UIView
UIWindow *MBWindowOf(NSView *view);        // enclosing UIWindow (the NSWindow content view)

// Method replacement: installs imp for sel on cls (adding it when cls only inherits sel) and
// returns the previous implementation visible to cls (never NULL if any class up the chain has it).
IMP MBSwizzle(Class cls, SEL sel, IMP imp);

// Drawing helpers (flipped UIView coordinates).
NSFont *MBNSFont(UIFont *font);
NSColor *MBNSColor(UIColor *color);
CGSize MBTextSize(NSString *s, UIFont *font);
void MBDrawText(NSString *s, UIFont *font, UIColor *color, CGPoint topLeft);
CGFloat MBLineHeight(UIFont *font);
void MBSetFill(CGContextRef c, UIColor *color);
void MBSetStroke(CGContextRef c, UIColor *color);
void MBAddRoundedRect(CGContextRef c, CGRect r, CGFloat radius);
void MBFillRoundedRect(CGContextRef c, CGRect r, CGFloat radius, UIColor *color);
void MBDrawImage(CGContextRef c, CGImageRef image, CGRect r);   // upright in a flipped view
UIColor *MBTintColor(UIView *view);
// The view's background as UIKit draws it: background colour (or layer backgroundColor), clipped
// to layer.cornerRadius, and the layer border. Returns the corner radius in effect.
CGFloat MBDrawViewBackground(UIView *view, UIColor *background, NSRect dirty);
CGFloat MBLayerCornerRadius(UIView *view, BOOL *masks);
UIColor *MBColor(int r, int g, int b, CGFloat a);
NSString *MBTruncate(NSString *s, UIFont *font, CGFloat width);

// Layout / constraints (MacboxUIKitLayout.m)
void MacboxUIKitSolveConstraints(UIView *root);
extern unsigned long MBFrameChangeCount;

// Text input (MacboxUIKitText.m): YES while NSWindow -makeFirstResponder: is running.
extern int MBMakingFirstResponder;

// Gestures (MacboxUIKitGestures.m), called by the touch pipeline (MacboxUIKitTouch.m).
NSArray *MBGestureRecognizersForTouch(UIView *hit, UITouch *touch, UIEvent *event);
void MBGestureDeliver(NSArray *recognizers, int phase, NSSet *touches, UIEvent *event); // phase: UITouchPhase
void MBGestureTick(NSArray *recognizers, NSTimeInterval now);
BOOL MBGestureWantsTicks(NSArray *recognizers);
BOOL MBGestureCancelsView(NSArray *recognizers);  // a recognizer took the touch from the view
void MBGestureTouchSequenceEnded(NSArray *recognizers);

// Presentation (MacboxUIKitViewController.m)
void MBPresentAlert(UIViewController *presenter, UIAlertController *alert, void (^completion)(void));

// Screen and scenes (MacboxUIKitScene.m)
BOOL MBScreenConfiguredSize(CGSize *size);   // NO: "native", use the X screen
UIEdgeInsets MBScreenSafeInsets(void);       // insets of a full-screen window
UIEdgeInsets MBSafeAreaInsets(UIView *view);
BOOL MBAppUsesScenes(void);                  // Info.plist has UIApplicationSceneManifest

// Animation engine (MacboxUIKitAnimation.m)
enum { MBPropFrame, MBPropAlpha, MBPropColor, MBPropTransform };
extern __unsafe_unretained UIView *MBAnimPassThrough;   // setters of this view go straight to NSView
extern CGFloat MBDrawAlpha;                             // effective alpha of the view being drawn
extern void *MBDrawAlphaContext;                        // ... in this context
BOOL MBAnimationsAllowed(void);
BOOL MBAnimInvolved(UIView *v, int prop);               // inside an animation block, or animating
void MBAnimSet(UIView *v, int prop, const double *newv, void (^apply)(void));
BOOL MBAnimModel(UIView *v, int prop, double *out);
void MBAnimateCustom(UIView *owner, NSString *key, NSTimeInterval duration, BOOL easeOut, void (^step)(double), void (^done)(BOOL));
void MBAnimCancelCustom(UIView *owner, NSString *key);
void MBAnimRemoveAll(UIView *v);
