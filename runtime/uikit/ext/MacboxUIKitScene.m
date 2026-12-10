// MacboxUIKitScene.m - compiled INTO UIKit.framework by runtime/uikit/build-uikit.sh.
//
// 1. The device screen: [UIScreen mainScreen].bounds and the safe-area insets of full-screen
//    windows. Default: the 393x852-point iPhone screen of runtime/desktop's Simulator, with a
//    54-point status bar and a 34-point home indicator (safe area {54, 0, 34, 0}).
//      MACBOX_UIKIT_SCREEN=WxH      another screen size (insets then default to zero)
//      MACBOX_UIKIT_SCREEN=native   the X screen, as upstream UIKit reports it (zero insets)
//      MACBOX_UIKIT_SAFE_AREA=T,L,B,R   explicit insets for full-screen windows
// 2. The scene lifecycle (UIScene, UIWindowScene, UISceneSession, UISceneConnectionOptions,
//    UISceneDelegate) driven by the Info.plist UIApplicationSceneManifest, as Xcode's templates
//    since iOS 13 use it. Clean-room, from Apple's public UIKit documentation.
// MACBOX_UIKIT_TRACE=scene prints what it does.
#import "MacboxUIKitInternal.h"
#import <UIKit/UIScene.h>
#import <UIKit/UIWindowScene.h>
#import <UIKit/UINib.h>

static BOOL MBSceneTrace(void) { return MacboxUIKitTrace("scene"); }

// ---------------------------------------------------------------------------------------------
// Screen configuration
static BOOL gScreenParsed, gScreenNative;
static CGSize gScreenSize;
static UIEdgeInsets gScreenInsets;

static void MBParseScreen(void)
{
	if (gScreenParsed) return;
	gScreenParsed = YES;
	const char *e = getenv("MACBOX_UIKIT_SCREEN");
	int w = 0, h = 0;
	BOOL deflt = NO;
	if (e && strcmp(e, "native") == 0) gScreenNative = YES;
	else if (e && sscanf(e, "%dx%d", &w, &h) == 2 && w > 0 && h > 0) gScreenSize = CGSizeMake(w, h);
	else { gScreenSize = CGSizeMake(393, 852); deflt = YES; }
	if (!gScreenNative && w == 393 && h == 852) deflt = YES;
	gScreenInsets = deflt ? UIEdgeInsetsMake(54, 0, 34, 0) : UIEdgeInsetsZero;
	const char *a = getenv("MACBOX_UIKIT_SAFE_AREA");
	double t, l, b, r;
	if (a && sscanf(a, "%lf,%lf,%lf,%lf", &t, &l, &b, &r) == 4) gScreenInsets = UIEdgeInsetsMake(t, l, b, r);
}

// NO for "native": the caller then uses the X screen.
BOOL MBScreenConfiguredSize(CGSize *size)
{
	MBParseScreen();
	if (gScreenNative) return NO;
	if (size) *size = gScreenSize;
	return YES;
}

UIEdgeInsets MBScreenSafeInsets(void) { MBParseScreen(); return gScreenInsets; }

// A window gets the screen's insets when it covers the whole screen.
static UIEdgeInsets MBWindowSafeInsets(UIWindow *w)
{
	UIEdgeInsets s = MBScreenSafeInsets();
	if (w == nil || (s.top == 0 && s.left == 0 && s.bottom == 0 && s.right == 0)) return UIEdgeInsetsZero;
	CGSize z = [[UIScreen mainScreen] bounds].size;
	NSRect b = [w bounds];
	if (b.size.width < z.width - 0.5 || b.size.height < z.height - 0.5) return UIEdgeInsetsZero;
	return s;
}

// -[UIView safeAreaInsets]: the part of the view that the window's insets cover, plus the owning
// controller's additionalSafeAreaInsets.
UIEdgeInsets MBSafeAreaInsets(UIView *v)
{
	UIEdgeInsets r = UIEdgeInsetsZero;
	UIWindow *w = MBWindowOf(v);
	UIEdgeInsets wi = MBWindowSafeInsets(w);
	if (w != nil && (wi.top > 0 || wi.left > 0 || wi.bottom > 0 || wi.right > 0)) {
		NSRect wb = [w bounds];
		NSRect f = v == (UIView *)w ? wb : [v convertRect:[v bounds] toView:w];
		r.top = fmax(0, fmin(f.size.height, wi.top - NSMinY(f)));
		r.bottom = fmax(0, fmin(f.size.height, NSMaxY(f) - (NSMaxY(wb) - wi.bottom)));
		r.left = fmax(0, fmin(f.size.width, wi.left - NSMinX(f)));
		r.right = fmax(0, fmin(f.size.width, NSMaxX(f) - (NSMaxX(wb) - wi.right)));
	}
	UIViewController *vc = MBOwnerViewController(v);
	if (vc) {
		UIEdgeInsets a = [vc additionalSafeAreaInsets];
		r.top += a.top; r.left += a.left; r.bottom += a.bottom; r.right += a.right;
	}
	return r;
}

// ---------------------------------------------------------------------------------------------
// `view.window` is the hosting NSWindow here (UIView is an NSView). Apps written for iOS read a few
// UIWindow properties through it; forward those to the UIWindow that is its content view.
@implementation NSWindow (MacboxUIWindowForwarding)
- (UIWindow *)macbox_uiWindowContent { id v = [self contentView]; return [v isKindOfClass:[UIWindow class]] ? v : nil; }
- (UIViewController *)rootViewController { return [[self macbox_uiWindowContent] rootViewController]; }
- (void)setRootViewController:(UIViewController *)vc { [[self macbox_uiWindowContent] setRootViewController:vc]; }
- (UIWindowScene *)windowScene { return [[self macbox_uiWindowContent] windowScene]; }
- (NSInteger)overrideUserInterfaceStyle { return [[self macbox_uiWindowContent] overrideUserInterfaceStyle]; }
- (void)setOverrideUserInterfaceStyle:(NSInteger)s { [[self macbox_uiWindowContent] setOverrideUserInterfaceStyle:s]; }
- (UIColor *)tintColor { return [[self macbox_uiWindowContent] tintColor]; }
- (void)setTintColor:(UIColor *)c { [[self macbox_uiWindowContent] setTintColor:c]; }
@end

// ---------------------------------------------------------------------------------------------
// Scenes
NSNotificationName const UISceneWillConnectNotification = @"UISceneWillConnectNotification";
NSNotificationName const UISceneDidDisconnectNotification = @"UISceneDidDisconnectNotification";
NSNotificationName const UISceneDidActivateNotification = @"UISceneDidActivateNotification";
NSNotificationName const UISceneWillDeactivateNotification = @"UISceneWillDeactivateNotification";
NSNotificationName const UISceneWillEnterForegroundNotification = @"UISceneWillEnterForegroundNotification";
NSNotificationName const UISceneDidEnterBackgroundNotification = @"UISceneDidEnterBackgroundNotification";

@implementation UISceneConnectionOptions
- (NSSet *)URLContexts { return [NSSet set]; }
- (NSSet *)userActivities { return [NSSet set]; }
- (NSString *)sourceApplication { return nil; }
- (id)shortcutItem { return nil; }
- (id)notificationResponse { return nil; }
- (id)handoffUserActivityType { return nil; }
- (id)cloudKitShareMetadata { return nil; }
@end

@interface UISceneSession ()
- (instancetype)initMacboxWithRole:(NSString *)role configuration:(UISceneConfiguration *)c;
- (void)macbox_setScene:(UIScene *)s;
- (void)macbox_setConfiguration:(UISceneConfiguration *)c;
@end

@implementation UISceneSession {
	__weak UIScene *_scene;
	NSString *_role, *_pid;
	UISceneConfiguration *_config;
	NSDictionary *_userInfo;
	id _restoration;
}
+ (BOOL)supportsSecureCoding { return YES; }
- (void)encodeWithCoder:(NSCoder *)c {}
- (instancetype)initWithCoder:(NSCoder *)c { return [self initMacboxWithRole:UIWindowSceneSessionRoleApplication configuration:nil]; }
- (instancetype)initMacboxWithRole:(NSString *)role configuration:(UISceneConfiguration *)c
{
	self = [super init];
	if (self) { _role = [role copy]; _config = [c copy]; _pid = [[NSUUID UUID] UUIDString]; }
	return self;
}
- (UIScene *)scene { return _scene; }
- (void)macbox_setScene:(UIScene *)s { _scene = s; }
- (UISceneSessionRole)role { return _role; }
- (UISceneConfiguration *)configuration { return _config; }
- (void)macbox_setConfiguration:(UISceneConfiguration *)c { _config = [c copy]; }
- (NSString *)persistentIdentifier { return _pid; }
- (NSDictionary *)userInfo { return _userInfo; }
- (void)setUserInfo:(NSDictionary *)u { _userInfo = [u copy]; }
- (id)stateRestorationActivity { return _restoration; }
- (void)setStateRestorationActivity:(id)a { _restoration = a; }
@end

@interface UIScene ()
- (void)macbox_setActivationState:(UISceneActivationState)s;
@end

@implementation UIScene {
	UISceneSession *_session;
	id<UISceneDelegate> _delegate;
	UISceneActivationState _state;
	NSString *_title;
}
- (instancetype)init
{
	self = [super init];
	if (self) _state = UISceneActivationStateUnattached;
	return self;
}
- (instancetype)initWithSession:(UISceneSession *)session connectionOptions:(UISceneConnectionOptions *)o
{
	self = [self init];
	if (self) { _session = session; [session macbox_setScene:self]; }
	return self;
}
- (UISceneSession *)session { return _session; }
- (id<UISceneDelegate>)delegate { return _delegate; }
- (void)setDelegate:(id<UISceneDelegate>)d { _delegate = d; }
- (UISceneActivationState)activationState { return _state; }
- (void)macbox_setActivationState:(UISceneActivationState)s { _state = s; }
- (NSString *)title { return _title ?: @""; }
- (void)setTitle:(NSString *)t { _title = [t copy]; }
@end

@implementation UIWindow (MacboxScenes)
- (instancetype)initWithWindowScene:(UIWindowScene *)scene
{
	self = [self initWithFrame:[[UIScreen mainScreen] bounds]];
	if (self) [self setWindowScene:scene];
	return self;
}
@end

static NSMutableSet *gScenes, *gSessions;

@implementation UIApplication (MacboxScenes)
- (NSSet *)connectedScenes { return gScenes ? [gScenes copy] : [NSSet set]; }
- (NSSet *)openSessions { return gSessions ? [gSessions copy] : [NSSet set]; }
- (BOOL)supportsMultipleScenes
{
	NSDictionary *m = [[NSBundle mainBundle] objectForInfoDictionaryKey:@"UIApplicationSceneManifest"];
	return [m isKindOfClass:[NSDictionary class]] && [m[@"UIApplicationSupportsMultipleScenes"] boolValue];
}
@end

static NSDictionary *MBSceneManifest(void)
{
	id m = [[NSBundle mainBundle] objectForInfoDictionaryKey:@"UIApplicationSceneManifest"];
	return [m isKindOfClass:[NSDictionary class]] ? m : nil;
}

// The manifest's configuration dictionaries for a role (UISceneConfigurations is keyed by role).
static NSArray *MBManifestConfigs(NSString *role)
{
	id configs = MBSceneManifest()[@"UISceneConfigurations"];
	id list = [configs isKindOfClass:[NSDictionary class]] ? configs[role] : nil;
	return [list isKindOfClass:[NSArray class]] ? list : @[];
}

static NSDictionary *MBManifestEntry(NSString *role, NSString *name)
{
	NSArray *list = MBManifestConfigs(role);
	if (name == nil) return [list firstObject];
	for (NSDictionary *d in list) if ([d isKindOfClass:[NSDictionary class]] && [d[@"UISceneConfigurationName"] isEqual:name]) return d;
	return nil;
}

static UISceneConfiguration *MBConfigFromEntry(NSDictionary *d, NSString *role)
{
	UISceneConfiguration *c = [UISceneConfiguration configurationWithName:d[@"UISceneConfigurationName"] sessionRole:role];
	NSString *dc = d[@"UISceneDelegateClassName"], *sc = d[@"UISceneClassName"];
	if (dc) c.delegateClass = NSClassFromString(dc) ?: NSClassFromString([[dc componentsSeparatedByString:@"."] lastObject]);
	if (sc) c.sceneClass = NSClassFromString(sc);
	return c;
}

static void MBSceneLog(const char *what, UIScene *s)
{
	if (MBSceneTrace()) fprintf(stderr, "[uikit-scene] %s %s\n", what, s ? object_getClassName(s) : "");
}

static void MBActivateScenes(void)
{
	for (UIScene *s in [gScenes copy]) {
		if ([s activationState] == UISceneActivationStateForegroundActive) continue;
		id<UISceneDelegate> d = [s delegate];
		NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
		if ([s activationState] != UISceneActivationStateForegroundInactive) {
			[s macbox_setActivationState:UISceneActivationStateForegroundInactive];
			MBSceneLog("sceneWillEnterForeground", s);
			[nc postNotificationName:UISceneWillEnterForegroundNotification object:s];
			if ([d respondsToSelector:@selector(sceneWillEnterForeground:)]) [d sceneWillEnterForeground:s];
		}
		[s macbox_setActivationState:UISceneActivationStateForegroundActive];
		MBSceneLog("sceneDidBecomeActive", s);
		if ([d respondsToSelector:@selector(sceneDidBecomeActive:)]) [d sceneDidBecomeActive:s];
		[nc postNotificationName:UISceneDidActivateNotification object:s];
	}
	MacboxUIKitScheduleUpdate();
}

static void MBDeactivateScenes(void)
{
	for (UIScene *s in [gScenes copy]) {
		if ([s activationState] != UISceneActivationStateForegroundActive) continue;
		id<UISceneDelegate> d = [s delegate];
		MBSceneLog("sceneWillResignActive", s);
		[[NSNotificationCenter defaultCenter] postNotificationName:UISceneWillDeactivateNotification object:s];
		if ([d respondsToSelector:@selector(sceneWillResignActive:)]) [d sceneWillResignActive:s];
		[s macbox_setActivationState:UISceneActivationStateForegroundInactive];
	}
}

BOOL MBAppUsesScenes(void) { return MBSceneManifest() != nil; }

// After -application:didFinishLaunchingWithOptions: (UIKit's order on iOS 13+).
static void MBConnectInitialScene(void)
{
	if (!MBAppUsesScenes() || [gScenes count] > 0) return;
	UIApplication *app = [UIApplication sharedApplication];
	id appDelegate = [app delegate];
	NSString *role = UIWindowSceneSessionRoleApplication;
	UISceneConnectionOptions *opts = [UISceneConnectionOptions new];
	NSDictionary *first = MBManifestEntry(role, nil);
	UISceneSession *session = [[UISceneSession alloc] initMacboxWithRole:role configuration:first ? MBConfigFromEntry(first, role) : nil];
	UISceneConfiguration *config = nil;
	if ([appDelegate respondsToSelector:@selector(application:configurationForConnectingSceneSession:options:)])
		config = [appDelegate application:app configurationForConnectingSceneSession:session options:opts];
	if (config == nil) config = [session configuration] ?: [UISceneConfiguration configurationWithName:nil sessionRole:role];
	// A configuration made in code by name takes its classes and storyboard from the manifest entry
	// of that name (Xcode's template returns [[UISceneConfiguration alloc] initWithName:...]).
	NSDictionary *entry = MBManifestEntry(role, [config name]) ?: ([config name] == nil ? first : nil);
	if (entry) {
		UISceneConfiguration *m = MBConfigFromEntry(entry, role);
		if ([config delegateClass] == Nil) config.delegateClass = m.delegateClass;
		if ([config sceneClass] == Nil) config.sceneClass = m.sceneClass;
	}
	[session macbox_setConfiguration:config];
	Class sceneClass = [config sceneClass];
	if (sceneClass == Nil || ![sceneClass isSubclassOfClass:[UIWindowScene class]]) sceneClass = [UIWindowScene class];
	UIWindowScene *scene = [[sceneClass alloc] initWithSession:session connectionOptions:opts];
	if (!gScenes) { gScenes = [NSMutableSet set]; gSessions = [NSMutableSet set]; }
	[gScenes addObject:scene];
	[gSessions addObject:session];
	id delegate = nil;
	Class dc = [config delegateClass];
	if (dc != Nil) { delegate = [[dc alloc] init]; [scene setDelegate:delegate]; }
	// UISceneStoryboardFile: the window and its initial controller exist before willConnect.
	NSString *sb = entry[@"UISceneStoryboardFile"];
	UIWindow *sbWindow = nil;
	if ([sb length] && NSClassFromString(@"UIStoryboard")) {
		UIViewController *root = [[UIStoryboard storyboardWithName:sb bundle:nil] instantiateInitialViewController];
		if (root) {
			sbWindow = [[UIWindow alloc] initWithWindowScene:scene];
			sbWindow.rootViewController = root;
			if ([delegate respondsToSelector:@selector(setWindow:)]) [delegate performSelector:@selector(setWindow:) withObject:sbWindow];
		}
		if (MBSceneTrace()) fprintf(stderr, "[uikit-scene] storyboard %s: root %s\n", [sb UTF8String], root ? object_getClassName(root) : "(none)");
	}
	if (MBSceneTrace())
		fprintf(stderr, "[uikit-scene] connect %s session role %s config \"%s\" delegate %s\n", object_getClassName(scene), [role UTF8String],
		        [[config name] UTF8String] ?: "(nil)", dc ? class_getName(dc) : "(none)");
	[[NSNotificationCenter defaultCenter] postNotificationName:UISceneWillConnectNotification object:scene];
	if ([delegate respondsToSelector:@selector(scene:willConnectToSession:options:)]) [delegate scene:scene willConnectToSession:session options:opts];
	if (sbWindow) [sbWindow makeKeyAndVisible];
	// Foreground now; active when the application becomes active (or already is).
	[scene macbox_setActivationState:UISceneActivationStateBackground];
	if ([app applicationState] == UIApplicationStateActive || [NSApp isActive]) MBActivateScenes();
	else {
		[scene macbox_setActivationState:UISceneActivationStateForegroundInactive];
		MBSceneLog("sceneWillEnterForeground", scene);
		[[NSNotificationCenter defaultCenter] postNotificationName:UISceneWillEnterForegroundNotification object:scene];
		if ([delegate respondsToSelector:@selector(sceneWillEnterForeground:)]) [delegate sceneWillEnterForeground:scene];
	}
	MacboxUIKitScheduleUpdate();
}

static IMP gOrigDidFinishLaunching;
@interface MBSceneHooks : NSObject
@end
@implementation MBSceneHooks
+ (void)load
{
	gOrigDidFinishLaunching = MBSwizzle([UIApplication class], @selector(applicationDidFinishLaunching:), imp_implementationWithBlock(^(UIApplication *app, NSNotification *n) {
		if (gOrigDidFinishLaunching) ((void (*)(id, SEL, id))gOrigDidFinishLaunching)(app, @selector(applicationDidFinishLaunching:), n);
		MBConnectInitialScene();
	}));
	NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
	[nc addObserver:self selector:@selector(didBecomeActive:) name:NSApplicationDidBecomeActiveNotification object:nil];
	[nc addObserver:self selector:@selector(willResignActive:) name:NSApplicationWillResignActiveNotification object:nil];
}
+ (void)didBecomeActive:(NSNotification *)n { if ([gScenes count]) MBActivateScenes(); }
+ (void)willResignActive:(NSNotification *)n { if ([gScenes count]) MBDeactivateScenes(); }
@end
