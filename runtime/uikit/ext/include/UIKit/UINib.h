// macbox runtime/uikit extension: UINib, UIStoryboard and nib-backed view controllers (absent from
// Darling UIKit at 0f49f030). Reads the compiled "NIBArchive" container that ibtool writes for
// iOS nibs and storyboards (format: runtime/uikit/NIB.md). Object graph keys follow UIKit's
// (UINibTopLevelObjectsKey, UINibConnectionsKey, UIRuntimeOutletConnection, UIProxyObject, ...);
// the per-class view keys supported are listed in NIB.md - a subset.
#pragma once
#import <Foundation/Foundation.h>
#import <UIKit/UIViewController.h>


extern NSString *const UINibExternalObjects;

@interface UINib : NSObject
+ (UINib *)nibWithNibName:(NSString *)name bundle:(NSBundle *)bundleOrNil;
+ (UINib *)nibWithData:(NSData *)data bundle:(NSBundle *)bundleOrNil;
- (NSArray *)instantiateWithOwner:(id)ownerOrNil options:(NSDictionary *)optionsOrNil;
@end

@interface NSBundle (UINibLoadingAdditions)
- (NSArray *)loadNibNamed:(NSString *)name owner:(id)owner options:(NSDictionary *)options;
@end

@interface NSObject (UINibLoadingAdditions)
- (void)awakeFromNib;
@end

@class UIStoryboard;

@interface UIViewController (MacboxNib)
- (instancetype)initWithNibName:(NSString *)nibNameOrNil bundle:(NSBundle *)nibBundleOrNil;
@property (nonatomic, readonly, copy) NSString *nibName;
@property (nonatomic, readonly, strong) NSBundle *nibBundle;
@property (nonatomic, readonly, strong) UIStoryboard *storyboard;
@property (nonatomic, readonly, getter=isViewLoaded) BOOL viewLoaded;
- (void)setView:(UIView *)view;
@end

@interface UIStoryboard : NSObject
+ (UIStoryboard *)storyboardWithName:(NSString *)name bundle:(NSBundle *)storyboardBundleOrNil;
- (__kindof UIViewController *)instantiateInitialViewController;
- (__kindof UIViewController *)instantiateViewControllerWithIdentifier:(NSString *)identifier;
@end
