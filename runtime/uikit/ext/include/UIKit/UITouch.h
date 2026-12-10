// macbox runtime/uikit extension: UITouch (absent from Darling UIKit at 0f49f030).
// Declarations follow Apple's public UIKit documentation (UITouch, UITouch.Phase); enum values are
// the documented ones. Only single-pointer touches exist: one X11 pointer drives one UITouch.
#pragma once
#import <Foundation/Foundation.h>
#import <CoreGraphics/CGGeometry.h>
@class UIView, UIWindow;

typedef NS_ENUM(NSInteger, UITouchPhase) {
    UITouchPhaseBegan = 0,
    UITouchPhaseMoved = 1,
    UITouchPhaseStationary = 2,
    UITouchPhaseEnded = 3,
    UITouchPhaseCancelled = 4,
    UITouchPhaseRegionEntered = 5,
    UITouchPhaseRegionMoved = 6,
    UITouchPhaseRegionExited = 7,
};

typedef NS_ENUM(NSInteger, UITouchType) {
    UITouchTypeDirect = 0,
    UITouchTypeIndirect = 1,
    UITouchTypePencil = 2,
    UITouchTypeIndirectPointer = 3,
};

@interface UITouch : NSObject
@property (nonatomic, readonly) NSTimeInterval timestamp;
@property (nonatomic, readonly) UITouchPhase phase;
@property (nonatomic, readonly) NSUInteger tapCount;
@property (nonatomic, readonly) UITouchType type;
@property (nonatomic, readonly) CGFloat majorRadius;
@property (nonatomic, readonly) CGFloat force;
@property (nonatomic, readonly) CGFloat maximumPossibleForce;
@property (nonatomic, readonly, strong) UIView *view;
@property (nonatomic, readonly, strong) UIWindow *window;
- (CGPoint)locationInView:(UIView *)view;
- (CGPoint)previousLocationInView:(UIView *)view;
@end
