// macbox runtime/uikit extension: UIEvent and the UIResponder touch methods (absent from Darling
// UIKit at 0f49f030). Names and values follow Apple's public UIKit documentation.
#pragma once
#import <Foundation/Foundation.h>
#import <UIKit/UIResponder.h>
#import <UIKit/UIView.h>
#import <UIKit/UITouch.h>
@class UIWindow;

typedef NS_ENUM(NSInteger, UIEventType) {
    UIEventTypeTouches = 0,
    UIEventTypeMotion = 1,
    UIEventTypeRemoteControl = 2,
    UIEventTypePresses = 3,
    UIEventTypeScroll = 10,
    UIEventTypeHover = 11,
    UIEventTypeTransform = 14,
};

typedef NS_ENUM(NSInteger, UIEventSubtype) {
    UIEventSubtypeNone = 0,
};

@interface UIEvent : NSObject
@property (nonatomic, readonly) UIEventType type;
@property (nonatomic, readonly) UIEventSubtype subtype;
@property (nonatomic, readonly) NSTimeInterval timestamp;
@property (nonatomic, readonly) NSSet<UITouch *> *allTouches;
- (NSSet<UITouch *> *)touchesForView:(UIView *)view;
- (NSSet<UITouch *> *)touchesForWindow:(UIWindow *)window;
@end

// Upstream's UIView is an NSView, not a UIResponder, so the touch methods are declared on both.
// The default implementations forward to the next responder, as UIKit's do:
// view -> its view controller (root view) -> superview -> ... -> UIWindow -> UIApplication -> delegate.
// -nextResponder is NOT overridden on UIView (NSView's AppKit chain must stay intact); the UIKit
// chain used for touch forwarding is internal. convertPoint:toView:/fromView: are NSView's.
@interface UIResponder (MacboxTouches)
- (void)touchesBegan:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event;
- (void)touchesMoved:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event;
- (void)touchesEnded:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event;
- (void)touchesCancelled:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event;
@end

@interface UIView (MacboxTouches)
@property (nonatomic, getter=isUserInteractionEnabled) BOOL userInteractionEnabled;
@property (nonatomic, getter=isMultipleTouchEnabled) BOOL multipleTouchEnabled;
- (UIView *)hitTest:(CGPoint)point withEvent:(UIEvent *)event;
- (BOOL)pointInside:(CGPoint)point withEvent:(UIEvent *)event;
- (void)touchesBegan:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event;
- (void)touchesMoved:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event;
- (void)touchesEnded:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event;
- (void)touchesCancelled:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event;
@end
