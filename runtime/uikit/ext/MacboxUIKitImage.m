// MacboxUIKitImage.m - compiled INTO UIKit.framework by runtime/uikit/build-uikit.sh.
//
// UIImage loading (imageNamed:, imageWithContentsOfFile:, imageWithData:) through Darling's ImageIO,
// UIImage drawing, UIImageJPEGRepresentation, and UIImageView with the UIViewContentMode rules.
// Clean-room, from Apple's public UIKit documentation. CGContextDrawImage draws bottom-up, and
// UIViews are flipped, so images are drawn through MBDrawImage (a local counter-flip).
// MACBOX_UIKIT_TRACE=image prints every imageNamed: lookup.
#import "MacboxUIKitInternal.h"
#import <UIKit/UIImageView.h>
#import <ImageIO/ImageIO.h>

static char kRenderingKey, kTintKey;

static CGImageRef MBDecode(NSData *data)
{
	if ([data length] == 0) return NULL;
	CGImageSourceRef src = CGImageSourceCreateWithData((__bridge CFDataRef)data, NULL);
	if (src == NULL) return NULL;
	CGImageRef img = CGImageSourceGetCount(src) > 0 ? CGImageSourceCreateImageAtIndex(src, 0, NULL) : NULL;
	CFRelease(src);
	return img;
}

static NSString *MBImagePath(NSBundle *bundle, NSString *name, CGFloat *scale)
{
	if (bundle == nil) bundle = [NSBundle mainBundle];
	NSString *base = [name stringByDeletingPathExtension], *ext = [name pathExtension];
	NSArray *exts = [ext length] ? @[ext] : @[@"png", @"jpg", @"jpeg", @"gif", @""];
	NSString *dir = [bundle resourcePath] ?: [bundle bundlePath];
	NSFileManager *fm = [NSFileManager defaultManager];
	for (NSString *suffix in @[@"@2x", @"", @"@3x", @"@1x"]) {
		for (NSString *e in exts) {
			NSString *file = [base stringByAppendingString:suffix];
			if ([e length]) file = [file stringByAppendingPathExtension:e];
			NSString *p = [dir stringByAppendingPathComponent:file];
			if ([fm fileExistsAtPath:p]) {
				*scale = [suffix isEqual:@"@2x"] ? 2 : ([suffix isEqual:@"@3x"] ? 3 : 1);
				return p;
			}
		}
	}
	return nil;
}

@implementation UIImage (MacboxAdditions)
+ (UIImage *)imageNamed:(NSString *)name { return [self imageNamed:name inBundle:nil compatibleWithTraitCollection:nil]; }
+ (UIImage *)imageNamed:(NSString *)name inBundle:(NSBundle *)bundle compatibleWithTraitCollection:(id)traits
{
	if ([name length] == 0) return nil;
	static NSMutableDictionary *cache;
	if (cache == nil) cache = [NSMutableDictionary dictionary];
	NSString *key = [NSString stringWithFormat:@"%p/%@", bundle, name];
	UIImage *hit = cache[key];
	if (hit) return hit;
	CGFloat scale = 1;
	NSString *path = MBImagePath(bundle, name, &scale);
	UIImage *img = path ? [[UIImage alloc] initWithData:[NSData dataWithContentsOfFile:path] scale:scale] : nil;
	if (MacboxUIKitTrace("image")) fprintf(stderr, "[uikit-image] imageNamed:%s -> %s %s\n", [name UTF8String], path ? [path UTF8String] : "(not found)", img ? [NSStringFromSize([img size]) UTF8String] : "");
	if (img) cache[key] = img;
	return img;
}
+ (UIImage *)imageWithContentsOfFile:(NSString *)path { return [[self alloc] initWithContentsOfFile:path]; }
+ (UIImage *)imageWithData:(NSData *)data { return [[self alloc] initWithData:data]; }
+ (UIImage *)imageWithData:(NSData *)data scale:(CGFloat)scale { return [[self alloc] initWithData:data scale:scale]; }
// SF Symbols are Apple artwork and are not shipped; apps get nil, as for a missing image.
+ (UIImage *)systemImageNamed:(NSString *)name
{
	if (MacboxUIKitTrace("image")) fprintf(stderr, "[uikit-image] systemImageNamed:%s -> nil (no SF Symbols)\n", [name UTF8String]);
	return nil;
}
- (instancetype)initWithContentsOfFile:(NSString *)path
{
	NSString *base = [[path lastPathComponent] stringByDeletingPathExtension];
	CGFloat scale = [base hasSuffix:@"@2x"] ? 2 : ([base hasSuffix:@"@3x"] ? 3 : 1);
	return [self initWithData:[NSData dataWithContentsOfFile:path] scale:scale];
}
- (instancetype)initWithData:(NSData *)data { return [self initWithData:data scale:1]; }
- (instancetype)initWithData:(NSData *)data scale:(CGFloat)scale
{
	CGImageRef img = MBDecode(data);
	if (img == NULL) return nil;
	self = [self initWithCGImage:img scale:scale > 0 ? scale : 1 orientation:UIImageOrientationUp];
	CGImageRelease(img);
	return self;
}
- (void)drawAtPoint:(CGPoint)p { CGSize s = [self size]; [self drawInRect:CGRectMake(p.x, p.y, s.width, s.height)]; }
- (void)drawInRect:(CGRect)r { [self drawInRect:r blendMode:kCGBlendModeNormal alpha:1]; }
- (void)drawInRect:(CGRect)r blendMode:(CGBlendMode)mode alpha:(CGFloat)alpha
{
	CGContextRef c = UIGraphicsGetCurrentContext();
	if (c == NULL) return;
	CGContextSaveGState(c);
	CGContextSetAlpha(c, alpha);
	MBDrawImage(c, [self CGImage], r);
	CGContextRestoreGState(c);
}
- (UIImageRenderingMode)renderingMode { return (UIImageRenderingMode)[objc_getAssociatedObject(self, &kRenderingKey) integerValue]; }
- (UIImage *)imageWithRenderingMode:(UIImageRenderingMode)mode
{
	UIImage *i = [[UIImage alloc] initWithCGImage:[self CGImage] scale:[self scale] orientation:[self imageOrientation]];
	objc_setAssociatedObject(i, &kRenderingKey, @(mode), OBJC_ASSOCIATION_RETAIN_NONATOMIC);
	return i;
}
// The tinted image is a real bitmap: every pixel takes the tint colour and keeps its own alpha
// (the June Onyx2D's CGContextClipToMask ignores the mask's alpha, so tinting at draw time would
// fill the whole rectangle).
- (UIImage *)imageWithTintColor:(UIColor *)color
{
	CGImageRef src = [self CGImage];
	size_t w = CGImageGetWidth(src), h = CGImageGetHeight(src);
	if (w == 0 || h == 0) return self;
	CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
	CGContextRef ctx = CGBitmapContextCreate(NULL, w, h, 8, w * 4, cs, kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
	CGColorSpaceRelease(cs);
	if (ctx == NULL) return self;
	CGContextDrawImage(ctx, CGRectMake(0, 0, w, h), src);
	uint8_t *p = CGBitmapContextGetData(ctx);
	CGFloat r = 0, g = 0, b = 0, a = 1;
	[color getRed:&r green:&g blue:&b alpha:&a];
	for (size_t i = 0; i < w * h; i++, p += 4) {
		double alpha = p[3] / 255.0 * a;
		p[0] = (uint8_t)lround(r * alpha * 255); p[1] = (uint8_t)lround(g * alpha * 255); p[2] = (uint8_t)lround(b * alpha * 255);
		p[3] = (uint8_t)lround(alpha * 255);
	}
	CGImageRef tinted = CGBitmapContextCreateImage(ctx);
	CGContextRelease(ctx);
	UIImage *out = [[UIImage alloc] initWithCGImage:tinted scale:[self scale] orientation:[self imageOrientation]];
	CGImageRelease(tinted);
	objc_setAssociatedObject(out, &kRenderingKey, @(UIImageRenderingModeAlwaysOriginal), OBJC_ASSOCIATION_RETAIN_NONATOMIC);
	objc_setAssociatedObject(out, &kTintKey, color, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
	return out;
}
- (UIImage *)resizableImageWithCapInsets:(UIEdgeInsets)i { return self; }
- (UIImage *)resizableImageWithCapInsets:(UIEdgeInsets)i resizingMode:(UIImageResizingMode)m { return self; }
@end

NSData *UIImageJPEGRepresentation(UIImage *image, CGFloat quality)
{
	CGImageRef bitmap = [image CGImage];
	if (bitmap == NULL) return nil;
	CFMutableDataRef data = CFDataCreateMutable(NULL, 0);
	CGImageDestinationRef dst = CGImageDestinationCreateWithData(data, CFSTR("public.jpeg"), 1, NULL);
	if (dst == NULL) { CFRelease(data); return nil; }
	NSDictionary *props = @{ (__bridge NSString *)kCGImageDestinationLossyCompressionQuality: @(quality) };
	CGImageDestinationAddImage(dst, bitmap, (__bridge CFDictionaryRef)props);
	BOOL ok = CGImageDestinationFinalize(dst);
	CFRelease(dst);
	if (!ok || CFDataGetLength(data) == 0) { CFRelease(data); return nil; }
	return CFBridgingRelease(data);
}

// layer.cornerRadius + masksToBounds: the June Onyx2D ignores non-rectangular clip paths, so the
// image is rendered into a bitmap the size of the view and the pixels outside the rounded
// rectangle are made transparent.
static CGImageRef MBRoundedImage(CGImageRef src, CGSize size, CGRect imageRect, CGFloat radius)
{
	size_t W = (size_t)ceil(size.width), H = (size_t)ceil(size.height);
	if (src == NULL || W == 0 || H == 0) return NULL;
	CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
	CGContextRef ctx = CGBitmapContextCreate(NULL, W, H, 8, W * 4, cs, kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
	CGColorSpaceRelease(cs);
	if (ctx == NULL) return NULL;
	CGContextDrawImage(ctx, CGRectMake(imageRect.origin.x, H - imageRect.origin.y - imageRect.size.height, imageRect.size.width, imageRect.size.height), src);
	uint8_t *p = CGBitmapContextGetData(ctx);
	radius = fmin(radius, fmin(W, H) / 2.0);
	for (size_t y = 0; y < H; y++) {
		for (size_t x = 0; x < W; x++, p += 4) {
			double px = x + 0.5, py = y + 0.5, cx = -1, cy = -1;
			if (px < radius) cx = radius; else if (px > W - radius) cx = W - radius;
			if (py < radius) cy = radius; else if (py > H - radius) cy = H - radius;
			if (cx < 0 || cy < 0) continue;
			double d = hypot(px - cx, py - cy) - radius; // > 0: outside the corner arc
			if (d <= -0.5) continue;
			double keep = d >= 0.5 ? 0 : 0.5 - d;
			p[0] = (uint8_t)(p[0] * keep); p[1] = (uint8_t)(p[1] * keep); p[2] = (uint8_t)(p[2] * keep); p[3] = (uint8_t)(p[3] * keep);
		}
	}
	CGImageRef out = CGBitmapContextCreateImage(ctx);
	CGContextRelease(ctx);
	return out;
}

// ---------------------------------------------------------------------------------------------
@implementation UIImageView {
	UIImage *_image, *_highlightedImage;
	BOOL _highlighted, _animating;
	NSArray *_animationImages;
	NSTimeInterval _duration;
	NSInteger _repeat;
}
- (instancetype)initWithImage:(UIImage *)image
{
	CGSize s = image ? [image size] : CGSizeZero;
	self = [self initWithFrame:CGRectMake(0, 0, s.width, s.height)];
	if (self) _image = image;
	return self;
}
- (instancetype)initWithImage:(UIImage *)image highlightedImage:(UIImage *)hi
{
	self = [self initWithImage:image];
	if (self) _highlightedImage = hi;
	return self;
}
- (instancetype)initWithFrame:(CGRect)frame
{
	self = [super initWithFrame:frame];
	if (self) [self setUserInteractionEnabled:NO];
	return self;
}
- (UIImage *)image { return _image; }
- (void)setImage:(UIImage *)i { if (_image == i) return; _image = i; [self invalidateIntrinsicContentSize]; [self setNeedsDisplay:YES]; }
- (UIImage *)highlightedImage { return _highlightedImage; }
- (void)setHighlightedImage:(UIImage *)i { _highlightedImage = i; [self setNeedsDisplay:YES]; }
- (BOOL)isHighlighted { return _highlighted; }
- (void)setHighlighted:(BOOL)h { _highlighted = h; [self setNeedsDisplay:YES]; }
- (NSArray *)animationImages { return _animationImages; }
- (void)setAnimationImages:(NSArray *)a { _animationImages = [a copy]; }
- (NSTimeInterval)animationDuration { return _duration; }
- (void)setAnimationDuration:(NSTimeInterval)d { _duration = d; }
- (NSInteger)animationRepeatCount { return _repeat; }
- (void)setAnimationRepeatCount:(NSInteger)n { _repeat = n; }
- (void)startAnimating { _animating = YES; }
- (void)stopAnimating { _animating = NO; }
- (BOOL)isAnimating { return _animating; }
- (CGSize)intrinsicContentSize { return _image ? [_image size] : CGSizeMake(UIViewNoIntrinsicMetric, UIViewNoIntrinsicMetric); }
- (CGSize)sizeThatFits:(CGSize)size { return _image ? [_image size] : CGSizeZero; }
- (UIImage *)macbox_current { return (_highlighted && _highlightedImage) ? _highlightedImage : (_image ?: [_animationImages firstObject]); }
- (CGRect)macbox_imageRect
{
	UIImage *img = [self macbox_current];
	NSRect b = [self bounds];
	if (img == nil) return CGRectZero;
	CGSize s = [img size];
	CGFloat W = b.size.width, H = b.size.height;
	switch ([self contentMode]) {
	case UIViewContentModeScaleToFill: case UIViewContentModeRedraw: return b;
	case UIViewContentModeScaleAspectFit:
	case UIViewContentModeScaleAspectFill: {
		if (s.width <= 0 || s.height <= 0) return b;
		CGFloat k = [self contentMode] == UIViewContentModeScaleAspectFit ? fmin(W / s.width, H / s.height) : fmax(W / s.width, H / s.height);
		CGFloat w = s.width * k, h = s.height * k;
		return CGRectMake(b.origin.x + (W - w) / 2, b.origin.y + (H - h) / 2, w, h);
	}
	case UIViewContentModeCenter: return CGRectMake(b.origin.x + (W - s.width) / 2, b.origin.y + (H - s.height) / 2, s.width, s.height);
	case UIViewContentModeTop: return CGRectMake(b.origin.x + (W - s.width) / 2, b.origin.y, s.width, s.height);
	case UIViewContentModeBottom: return CGRectMake(b.origin.x + (W - s.width) / 2, b.origin.y + H - s.height, s.width, s.height);
	case UIViewContentModeLeft: return CGRectMake(b.origin.x, b.origin.y + (H - s.height) / 2, s.width, s.height);
	case UIViewContentModeRight: return CGRectMake(b.origin.x + W - s.width, b.origin.y + (H - s.height) / 2, s.width, s.height);
	case UIViewContentModeTopLeft: return CGRectMake(b.origin.x, b.origin.y, s.width, s.height);
	case UIViewContentModeTopRight: return CGRectMake(b.origin.x + W - s.width, b.origin.y, s.width, s.height);
	case UIViewContentModeBottomLeft: return CGRectMake(b.origin.x, b.origin.y + H - s.height, s.width, s.height);
	case UIViewContentModeBottomRight: return CGRectMake(b.origin.x + W - s.width, b.origin.y + H - s.height, s.width, s.height);
	}
	return b;
}
- (void)drawRect:(NSRect)dirty
{
	[super drawRect:dirty]; // background colour
	UIImage *img = [self macbox_current];
	if (img == nil) return;
	CGContextRef c = UIGraphicsGetCurrentContext();
	CGContextSaveGState(c);
	CGContextClipToRect(c, [self bounds]); // aspect-fill overflows are clipped, as with clipsToBounds
	BOOL masks = NO;
	CGFloat radius = MBLayerCornerRadius(self, &masks);
	if (masks && radius > 0 && [img renderingMode] != UIImageRenderingModeAlwaysTemplate) {
		CGImageRef rounded = MBRoundedImage([img CGImage], [self bounds].size, [self macbox_imageRect], radius);
		if (rounded) { MBDrawImage(c, rounded, [self bounds]); CGImageRelease(rounded); CGContextRestoreGState(c); return; }
	}
	if ([img renderingMode] == UIImageRenderingModeAlwaysTemplate)
		[[img imageWithTintColor:MBTintColor(self)] drawInRect:[self macbox_imageRect]];
	else [img drawInRect:[self macbox_imageRect]];
	CGContextRestoreGState(c);
}
@end
