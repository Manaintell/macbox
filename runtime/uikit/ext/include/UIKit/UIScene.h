// macbox runtime/uikit extension: the iOS 13 scene lifecycle (UIScene, UISceneSession,
// UISceneConnectionOptions, UISceneDelegate, UIWindowSceneDelegate) that Darling's UIKit
// (0f49f030) lacks. Names and semantics follow Apple's public UIKit documentation. Implemented in
// ext/MacboxUIKitScene.m.
//
// At launch, after -application:didFinishLaunchingWithOptions:, an app whose Info.plist has
// UIApplicationSceneManifest gets one UIWindowScene: the app delegate's
// -application:configurationForConnectingSceneSession:options: (or the manifest's first
// configuration for UIWindowSceneSessionRoleApplication) picks the configuration, the delegate
// class comes from it or from the manifest entry of the same name (UISceneDelegateClassName),
// UISceneStoryboardFile builds the window, and the delegate gets
// scene:willConnectToSession:options:, sceneWillEnterForeground: and sceneDidBecomeActive:.
// An app without the manifest takes the classic UIApplicationDelegate path unchanged.
#pragma once
#import <Foundation/Foundation.h>
#import <UIKit/UIResponder.h>
#import <UIKit/UIApplication.h>
#import <UIKit/UISceneConfiguration.h>

NS_ASSUME_NONNULL_BEGIN

@class UIScene, UISceneSession, UISceneConnectionOptions, UIWindow, UIWindowScene;

typedef NS_ENUM(NSInteger, UISceneActivationState) {
    UISceneActivationStateUnattached = -1,
    UISceneActivationStateForegroundActive,
    UISceneActivationStateForegroundInactive,
    UISceneActivationStateBackground
};

extern NSNotificationName const UISceneWillConnectNotification;
extern NSNotificationName const UISceneDidDisconnectNotification;
extern NSNotificationName const UISceneDidActivateNotification;
extern NSNotificationName const UISceneWillDeactivateNotification;
extern NSNotificationName const UISceneWillEnterForegroundNotification;
extern NSNotificationName const UISceneDidEnterBackgroundNotification;

@protocol UISceneDelegate <NSObject>
@optional
- (void)scene:(UIScene *)scene willConnectToSession:(UISceneSession *)session options:(UISceneConnectionOptions *)connectionOptions;
- (void)sceneDidDisconnect:(UIScene *)scene;
- (void)sceneDidBecomeActive:(UIScene *)scene;
- (void)sceneWillResignActive:(UIScene *)scene;
- (void)sceneWillEnterForeground:(UIScene *)scene;
- (void)sceneDidEnterBackground:(UIScene *)scene;
- (void)scene:(UIScene *)scene openURLContexts:(NSSet *)URLContexts;
@end

@protocol UIWindowSceneDelegate <UISceneDelegate>
@optional
@property (nullable, nonatomic, strong) UIWindow *window;
@end

@interface UISceneConnectionOptions : NSObject
@property (nonatomic, readonly) NSSet *URLContexts;          // empty: no URL launches here
@property (nonatomic, readonly) NSSet *userActivities;       // empty
@property (nonatomic, readonly, nullable) NSString *sourceApplication;
@property (nonatomic, readonly, nullable) id shortcutItem;
@property (nonatomic, readonly, nullable) id notificationResponse;
@property (nonatomic, readonly, nullable) id handoffUserActivityType;
@property (nonatomic, readonly, nullable) id cloudKitShareMetadata;
@end

@interface UISceneSession : NSObject <NSSecureCoding>
@property (nonatomic, readonly, nullable) UIScene *scene;
@property (nonatomic, readonly) UISceneSessionRole role;
@property (nonatomic, readonly, copy) UISceneConfiguration *configuration;
@property (nonatomic, readonly) NSString *persistentIdentifier;
@property (nonatomic, nullable) NSDictionary<NSString *, id> *userInfo;
@property (nonatomic, nullable) id stateRestorationActivity;
@end

@interface UIScene : UIResponder
- (instancetype)initWithSession:(UISceneSession *)session connectionOptions:(UISceneConnectionOptions *)connectionOptions;
@property (nonatomic, readonly) UISceneSession *session;
@property (nullable, nonatomic, strong) id<UISceneDelegate> delegate;
@property (nonatomic, readonly) UISceneActivationState activationState;
@property (nonatomic, copy, null_resettable) NSString *title;
@end

@interface UIApplication (MacboxScenes)
@property (nonatomic, readonly) NSSet<UIScene *> *connectedScenes;
@property (nonatomic, readonly) NSSet<UISceneSession *> *openSessions;
@property (nonatomic, readonly) BOOL supportsMultipleScenes;
@end

// The UIApplicationDelegate scene methods (iOS 13). Declared here as a protocol the delegate may
// adopt; UIKit only checks respondsToSelector:.
@protocol MacboxUIApplicationSceneDelegate <NSObject>
@optional
- (UISceneConfiguration *)application:(id)application configurationForConnectingSceneSession:(UISceneSession *)connectingSceneSession options:(UISceneConnectionOptions *)options;
- (void)application:(id)application didDiscardSceneSessions:(NSSet<UISceneSession *> *)sceneSessions;
@end

NS_ASSUME_NONNULL_END
