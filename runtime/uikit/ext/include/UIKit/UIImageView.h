// macbox runtime/uikit extension: UIImageView and the UIImage loading/drawing API absent from
// Darling UIKit at 0f49f030 (it has CGImage-backed UIImage only). After Apple's public UIKit
// documentation; implemented in ext/MacboxUIKitImage.m. Images decode through Darling's ImageIO
// (PNG, JPEG, GIF, ...). imageNamed: looks in the main bundle for name, name.png, name@2x.png and
// name@3x.png (scale taken from the suffix); asset catalogs (.car) are not read.
#pragma once
#import <UIKit/MacboxUIKitAdditions.h>
#import <UIKit/UIImage.h>

typedef NS_ENUM(NSInteger, UIImageRenderingMode) {
    UIImageRenderingModeAutomatic,
    UIImageRenderingModeAlwaysOriginal,
    UIImageRenderingModeAlwaysTemplate,
};

typedef NS_ENUM(NSInteger, UIImageResizingMode) {
    UIImageResizingModeTile,
    UIImageResizingModeStretch,
};

NS_ASSUME_NONNULL_BEGIN

@interface UIImage (MacboxAdditions)
+ (nullable UIImage *)imageNamed:(NSString *)name;
+ (nullable UIImage *)imageNamed:(NSString *)name inBundle:(nullable NSBundle *)bundle compatibleWithTraitCollection:(nullable id)traits;
+ (nullable UIImage *)imageWithContentsOfFile:(NSString *)path;
+ (nullable UIImage *)imageWithData:(NSData *)data;
+ (nullable UIImage *)imageWithData:(NSData *)data scale:(CGFloat)scale;
+ (nullable UIImage *)systemImageNamed:(NSString *)name;
- (nullable instancetype)initWithContentsOfFile:(NSString *)path;
- (nullable instancetype)initWithData:(NSData *)data;
- (nullable instancetype)initWithData:(NSData *)data scale:(CGFloat)scale;
- (void)drawAtPoint:(CGPoint)point;
- (void)drawInRect:(CGRect)rect;
- (void)drawInRect:(CGRect)rect blendMode:(CGBlendMode)blendMode alpha:(CGFloat)alpha;
- (UIImage *)imageWithRenderingMode:(UIImageRenderingMode)renderingMode;
- (UIImage *)imageWithTintColor:(UIColor *)color;
- (UIImage *)resizableImageWithCapInsets:(UIEdgeInsets)capInsets;
- (UIImage *)resizableImageWithCapInsets:(UIEdgeInsets)capInsets resizingMode:(UIImageResizingMode)resizingMode;
@property (nonatomic, readonly) UIImageRenderingMode renderingMode;
@end

FOUNDATION_EXPORT NSData * _Nullable UIImageJPEGRepresentation(UIImage *image, CGFloat compressionQuality);

@interface UIImageView : UIView
- (instancetype)initWithImage:(nullable UIImage *)image;
- (instancetype)initWithImage:(nullable UIImage *)image highlightedImage:(nullable UIImage *)highlightedImage;
@property (nonatomic, strong, nullable) UIImage *image;
@property (nonatomic, strong, nullable) UIImage *highlightedImage;
@property (nonatomic, getter=isHighlighted) BOOL highlighted;
@property (nonatomic, copy, nullable) NSArray<UIImage *> *animationImages;
@property (nonatomic) NSTimeInterval animationDuration;
@property (nonatomic) NSInteger animationRepeatCount;
- (void)startAnimating;
- (void)stopAnimating;
@property (nonatomic, readonly, getter=isAnimating) BOOL animating;
// The rectangle (in the view) the image is drawn into for the current contentMode.
- (CGRect)macbox_imageRect;
@end

NS_ASSUME_NONNULL_END
