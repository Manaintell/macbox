/*
 This file is part of Darling.

 Copyright (C) 2026 Darling Team

 Darling is free software: you can redistribute it and/or modify
 it under the terms of the GNU General Public License as published by
 the Free Software Foundation, either version 3 of the License, or
 (at your option) any later version.
*/

// macbox runtime/uikit: replaces upstream's UIWindowScene.h (0f49f030), whose UIWindowScene is an
// NSObject "because UIScene is not implemented". The extension implements UIScene
// (ext/include/UIKit/UIScene.h), so UIWindowScene is a UIScene, as on iOS. The ivar block and
// the two properties are upstream's, unchanged, so upstream's UIWindowScene.m and UIWindow.m
// compile against this header as they are.

#ifndef UIKIT_UIWINDOWSCENE_H
#define UIKIT_UIWINDOWSCENE_H

#import <Foundation/NSObject.h>
#import <Foundation/NSArray.h>
#import <UIKit/UIScene.h>
#import <UIKit/UIWindow.h>
#import <AppKit/NSWindow.h>

NS_ASSUME_NONNULL_BEGIN

@class UIWindow;

@interface UIWindowScene : UIScene {
@package
	NSMutableArray *_uiWindows;
}

/* The windows whose windowScene is this scene, in the order they joined. */
@property (nonatomic, readonly) NSArray<UIWindow *> *windows;

/* The window of this scene whose hosting window is the key window, else nil. */
@property (nonatomic, readonly, nullable) UIWindow *keyWindow;

@end

@class UIViewController;
// `view.window` is the hosting NSWindow (UIView is an NSView here); these read through to the
// UIWindow that is its content view, so iOS code such as self.view.window.rootViewController works.
@interface NSWindow (MacboxUIWindowForwarding)
@property (nonatomic, strong, nullable) UIViewController *rootViewController;
@property (nonatomic, readonly, nullable) UIWindowScene *windowScene;
@property (nonatomic) NSInteger overrideUserInterfaceStyle;
@end

@interface UIWindow (MacboxScenes)
/* A window sized to the main screen, in windowScene (iOS 13). */
- (instancetype)initWithWindowScene:(UIWindowScene *)windowScene;
@end

NS_ASSUME_NONNULL_END

#endif /* UIKIT_UIWINDOWSCENE_H */
