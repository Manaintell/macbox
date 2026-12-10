# UIKit API coverage of the macbox UIKit runtime

This file answers one question: which UIKit API do typical apps call that the runtime does not
have yet? The UIKit measured is the one built by `build-uikit.sh`: Darling HEAD `0f49f030` plus
`ext/` and `compat/`. The numbers below are for the build with the third round of `ext/`
(collection views, scenes and tab bars, animations, scroll-view zoom/paging/refresh, search bar
and pickers), measured on 2026-12-10.

## Before and after

| measure | first `ext/` | second `ext/` | third `ext/` (this tree) |
|---|---|---|---|
| UIKit binary | 225,320 bytes, 35 classes | 820,744 bytes, 95 classes | 1,173,568 bytes, 133 classes (sha256 `b5cf8262...`, the acceptance run's build) |
| rea `class_t` records / categories / methods | 70 / 8 / 390 | 190 / 29 / 1,604 | 266 / 35 / 2,214 |
| UIKit classes the six samples reference | 42 | 42 | 42 |
| ... present in the macbox UIKit | 16 | 33 | **42** |
| ... missing | 26 | 9 | **0** |
| selectors the samples send that nothing implements | 91 of 158 | 13 of 158 | **1 of 158** (`systemImageNamed:`, installed at run time; see below) |
| constants the samples use that are missing | 2 of 3 | 0 of 3 | 0 of 3 |
| samples that compile and link unmodified (with a `main` shim) | not measured | 3 of 6 | **6 of 6** |
| samples that run, driven by `tests/samples-e2e.sh` | not measured | not measured | **6 of 6** (20 of 20 checks) |

`systemImageNamed:` is the one selector the static scan cannot see: `ext/MacboxUIKitSymbols.m`
installs it on first use through `+resolveClassMethod:` (runtime/fonts' SF Symbols shim when it is
installed, built-in glyphs otherwise), so it is absent from the binary's method lists by design.
Sample 04 calls it and draws its gear icon (`tests/samples-e2e.sh` check "04: Settings tab").

All six samples now compile, link and run. They are fragments, so `tests/coverage/shims/` adds
what an Xcode project would: a `main` (01, 04), a `main` plus an app delegate (02, 03, 05), and for
06, which has its own `main`, the scene manifest of Xcode's iOS App template in its Info.plist
(`build-app.sh --plist`). The samples themselves are unmodified (`git diff --stat
tests/coverage/samples` is empty). `tests/samples-e2e.sh` launches each on the 393x852 device
screen and drives it: 01 pushes a row and adds an item through the alert, 02 types into the
Auto Layout form, 03 shows the photo grid and pushes the zooming detail, 04 switches tabs, 05 pans
the card (it springs back to the centre) and swipes it away, 06 connects its scene from the
manifest and shows "Hello".

## How it was measured

1. **What the framework exports.** Run
   `rea inspect-native-dispatch-metadata <uikit-out>/UIKit.framework/Versions/A/UIKit --format json`
   (rea 6.7.0, provider `native-macos` `apple-metadata-reader-1`).
   - It decoded 266 `class_t` records (133 classes plus their metaclasses), 35 categories and
     2,214 methods (third round; 190 / 29 / 1,604 after the second).
   - Coverage facets: `objc_class_method_ivar_metadata` is complete. `pointer_fixups` is
     partial, because rebase and bind opcodes are not decoded. That does not affect class and
     method names.
   - The records were reduced to `tests/coverage/uikit-exports.json`, which maps each class to
     its superclass, instance selectors and class selectors.
2. **What typical apps use.** `tests/coverage/samples/*.m` holds six small apps written for this
   survey in the usual UIKit styles:
   - a table and navigation to-do list;
   - an Auto Layout login form;
   - a collection-view gallery with a zoomable scroll view;
   - a tab-bar settings screen;
   - gestures and animations;
   - a scene-based template app.

   They were written before this work and are not modified by it.
3. **The comparison.** `tools/uikit-coverage.py` scans the samples. It counts:
   - classes: types, class-message receivers and superclasses;
   - `UI*()` functions;
   - exported constants;
   - selectors: message sends plus dot-syntax getters and setters, minus the samples' own
     properties and methods.

   It then compares them with three sources:
   - the rea export list;
   - the symbol table of the UIKit binary;
   - the method-name strings of Darling's AppKit and Foundation. UIView is an NSView there, so
     NSView and NSResponder methods are inherited.

   A selector found anywhere counts as present. This over-states coverage: a selector can exist
   on the wrong class.

To reproduce, run REA and the reduction in the "Reproduce" section below, then:

```
python3 tools/uikit-coverage.py --exports tests/coverage/uikit-exports.json --uikit-bin UIKit \
  --objc-bin AppKit --objc-bin Foundation --headers <uikit-out>/include tests/coverage/samples
```

## What the built UIKit.framework exports (rea inspect-native-dispatch-metadata)

`(category)` rows are categories on classes from other images: `NSLayoutConstraint`,
`NSLayoutAnchor` and `NSLayoutDimension` (Darling's Foundation exports stub classes of those
names, so the Auto Layout API is added to them), `CALayer` (styling properties), `NSIndexPath`
(`row`/`section`/`item`), `NSValue` (geometry), `NSBundle` (nib loading), `NSScreen` and `NSView`
(compat), and `NSWindow` (`rootViewController`, `windowScene` and `overrideUserInterfaceStyle`
read through to the UIWindow, because `view.window` is the NSWindow here). `CADisplayLink` is
a class of its own: Darling's June QuartzCore has none. Categories that the extension adds to upstream
UIKit classes are counted in those classes' rows.

| class | superclass | instance methods | class methods |
|---|---|---|---|
| `CADisplayLink` | NSObject | 15 | 1 |
| `CALayer` | (category) | 24 | 0 |
| `DarlingUIControlAction` | NSObject | 1 | 0 |
| `MacboxBoldSystemFontFix` | NSObject | 0 | 1 |
| `MacboxLaunchActivation` | NSObject | 0 | 3 |
| `MacboxMainStoryboard` | NSObject | 0 | 3 |
| `MBAlertButton` | UIControl | 8 | 0 |
| `MBAlertExtra` | NSObject | 1 | 0 |
| `MBAlertView` | UIView | 17 | 0 |
| `MBAnchorState` | NSObject | 1 | 0 |
| `MBAnimGroup` | NSObject | 1 | 0 |
| `MBAnimRecord` | NSObject | 2 | 0 |
| `MBAnimTicker` | NSObject | 0 | 1 |
| `MBBarButton` | UIControl | 11 | 0 |
| `MBButtonState` | NSObject | 1 | 0 |
| `MBButtonTitleLabel` | UILabel | 7 | 0 |
| `MBConstraintState` | NSObject | 1 | 0 |
| `MBCrashReport` | NSObject | 0 | 1 |
| `MBDateWheel` | UIPickerView | 8 | 0 |
| `MBLabelState` | NSObject | 2 | 0 |
| `MBLayerAnimationHook` | NSObject | 0 | 1 |
| `MBLayerStyle` | NSObject | 3 | 0 |
| `MBLayoutContainer` | NSObject | 8 | 0 |
| `MBLayoutEnvironment` | NSObject | 4 | 0 |
| `MBNavView` | UIView | 5 | 0 |
| `MBNibArchiveDecoder` | NSCoder | 31 | 0 |
| `MBPreparedLayoutStore` | NSObject | 5 | 0 |
| `MBRowControl` | UIControl | 10 | 0 |
| `MBRunner` | NSObject | 0 | 2 |
| `MBSceneHooks` | NSObject | 0 | 3 |
| `MBScreenSize` | NSObject | 0 | 1 |
| `MBSearchFieldGlue` | NSObject | 10 | 0 |
| `MBSectionInfo` | NSObject | 4 | 0 |
| `MBTabView` | UIView | 4 | 0 |
| `MBTargetAction` | NSObject | 1 | 0 |
| `MBTextHooks` | NSObject | 0 | 1 |
| `MBTrack` | NSObject | 1 | 0 |
| `MBTrackingTicker` | NSObject | 0 | 1 |
| `MBVCState` | NSObject | 2 | 0 |
| `MBViewBackgroundHook` | NSObject | 0 | 1 |
| `MBViewState` | NSObject | 2 | 0 |
| `MBWindowHooks` | NSObject | 0 | 1 |
| `NSBundle` | (category) | 1 | 0 |
| `NSCollectionLayoutBoundarySupplementaryItem` | NSCollectionLayoutItem | 7 | 1 |
| `NSCollectionLayoutDimension` | NSObject | 8 | 4 |
| `NSCollectionLayoutEdgeSpacing` | NSObject | 8 | 1 |
| `NSCollectionLayoutGroup` | NSCollectionLayoutItem | 6 | 7 |
| `NSCollectionLayoutItem` | NSObject | 7 | 2 |
| `NSCollectionLayoutSection` | NSObject | 11 | 1 |
| `NSCollectionLayoutSize` | NSObject | 6 | 1 |
| `NSCollectionLayoutSpacing` | NSObject | 6 | 2 |
| `NSIndexPath` | (category) | 3 | 2 |
| `NSLayoutAnchor` | (category) | 10 | 0 |
| `NSLayoutConstraint` | (category) | 19 | 4 |
| `NSLayoutDimension` | (category) | 9 | 0 |
| `NSLayoutXAxisAnchor` | NSLayoutAnchor | 2 | 0 |
| `NSLayoutYAxisAnchor` | NSLayoutAnchor | 2 | 0 |
| `NSScreen` | (category) | 1 | 0 |
| `NSValue` | (category) | 5 | 5 |
| `NSView` | (category) | 2 | 0 |
| `NSWindow` | (category) | 8 | 0 |
| `UIActivityIndicatorView` | UIView | 14 | 0 |
| `UIAlertAction` | NSObject | 5 | 1 |
| `UIAlertController` | UIViewController | 11 | 1 |
| `UIApplication` | UIResponder | 21 | 1 |
| `UIBarButtonItem` | UIBarItem | 21 | 2 |
| `UIBarItem` | NSObject | 9 | 0 |
| `UIBitmapImageContextFrame` | NSObject | 4 | 0 |
| `UIButton` | UIControl | 18 | 3 |
| `UICollectionReusableView` | UIView | 6 | 0 |
| `UICollectionView` | UIScrollView | 68 | 0 |
| `UICollectionViewCell` | UICollectionReusableView | 19 | 0 |
| `UICollectionViewCompositionalLayout` | UICollectionViewLayout | 16 | 0 |
| `UICollectionViewCompositionalLayoutConfiguration` | NSObject | 8 | 0 |
| `UICollectionViewController` | UIViewController | 12 | 0 |
| `UICollectionViewFlowLayout` | UICollectionViewLayout | 28 | 0 |
| `UICollectionViewLayout` | NSObject | 12 | 1 |
| `UICollectionViewLayoutAttributes` | NSObject | 24 | 3 |
| `UIColor` | NSObject | 16 | 55 |
| `UIContextualAction` | NSObject | 9 | 1 |
| `UIControl` | UIView | 25 | 0 |
| `UIDatePicker` | UIControl | 35 | 0 |
| `UIDevice` | NSObject | 11 | 1 |
| `UIEvent` | NSObject | 7 | 0 |
| `UIFeedbackGenerator` | NSObject | 1 | 0 |
| `UIFont` | NSObject | 12 | 11 |
| `UIGestureRecognizer` | NSObject | 42 | 0 |
| `UIImage` | NSObject | 20 | 8 |
| `UIImageView` | UIView | 24 | 0 |
| `UIImpactFeedbackGenerator` | UIFeedbackGenerator | 3 | 0 |
| `UILabel` | UIView | 34 | 1 |
| `UILayoutGuide` | NSObject | 20 | 0 |
| `UIListContentConfiguration` | NSObject | 11 | 6 |
| `UILongPressGestureRecognizer` | UIGestureRecognizer | 16 | 0 |
| `UINavigationBar` | UIView | 33 | 0 |
| `UINavigationController` | UIViewController | 37 | 0 |
| `UINavigationItem` | NSObject | 38 | 0 |
| `UINib` | NSObject | 2 | 2 |
| `UINotificationFeedbackGenerator` | UIFeedbackGenerator | 1 | 0 |
| `UIPanGestureRecognizer` | UIGestureRecognizer | 13 | 0 |
| `UIPickerView` | UIView | 31 | 0 |
| `UIPinchGestureRecognizer` | UIGestureRecognizer | 4 | 0 |
| `UIProgressView` | UIView | 13 | 0 |
| `UIProxyObject` | NSObject | 3 | 0 |
| `UIRefreshControl` | UIControl | 13 | 0 |
| `UIResponder` | NSObject | 13 | 0 |
| `UIRotationGestureRecognizer` | UIGestureRecognizer | 4 | 0 |
| `UIRuntimeEventConnection` | UIRuntimeOutletConnection | 2 | 0 |
| `UIRuntimeOutletConnection` | NSObject | 7 | 0 |
| `UIScene` | UIResponder | 10 | 0 |
| `UISceneConfiguration` | NSObject | 10 | 1 |
| `UISceneConnectionOptions` | NSObject | 7 | 0 |
| `UISceneSession` | NSObject | 14 | 1 |
| `UIScreen` | NSObject | 5 | 2 |
| `UIScreenEdgePanGestureRecognizer` | UIPanGestureRecognizer | 3 | 0 |
| `UIScrollView` | UIView | 67 | 0 |
| `UISearchBar` | UIView | 40 | 0 |
| `UISearchController` | UIViewController | 23 | 0 |
| `UISearchTextField` | UITextField | 0 | 0 |
| `UISegmentedControl` | UIControl | 23 | 0 |
| `UISelectionFeedbackGenerator` | UIFeedbackGenerator | 1 | 0 |
| `UISlider` | UIControl | 25 | 0 |
| `UIStackView` | UIView | 23 | 0 |
| `UIStepper` | UIControl | 18 | 0 |
| `UIStoryboard` | NSObject | 3 | 1 |
| `UISwipeActionsConfiguration` | NSObject | 4 | 1 |
| `UISwipeGestureRecognizer` | UIGestureRecognizer | 9 | 0 |
| `UISwitch` | UIControl | 14 | 0 |
| `UITabBar` | UIView | 36 | 0 |
| `UITabBarController` | UIViewController | 24 | 0 |
| `UITabBarItem` | UIBarItem | 15 | 0 |
| `UITableView` | UIScrollView | 112 | 0 |
| `UITableViewCell` | UIView | 57 | 0 |
| `UITableViewController` | UIViewController | 15 | 0 |
| `UITableViewHeaderFooterView` | UIView | 9 | 0 |
| `UITapGestureRecognizer` | UIGestureRecognizer | 11 | 0 |
| `UITextField` | UIControl | 86 | 0 |
| `UITextView` | UIScrollView | 50 | 0 |
| `UITouch` | NSObject | 13 | 0 |
| `UIView` | NSView | 123 | 13 |
| `UIViewController` | UIResponder | 71 | 1 |
| `UIWindow` | UIView | 11 | 1 |
| `UIWindowScene` | UIScene | 4 | 0 |

## Ranked report

Samples: 6 files (01_todo_list.m, 02_login_form.m, 03_gallery.m, 04_settings.m, 05_animation_gestures.m, 06_scene_app.m).

UIKit classes referenced: 42; present in the macbox UIKit: 42; missing: 0.

### Missing classes (ranked by number of samples, then uses)

| # | class | samples | uses |
|---|---|---|---|

### Present classes

`UIViewController`, `UIColor`, `UIWindow`, `UINavigationController`, `UIApplication`, `UIResponder`, `UITableView`, `UITableViewCell`, `UITextField`, `UIView`, `UILabel`, `UIImage`, `UIScreen`, `UITableViewController`, `UIImageView`, `UIScene`, `UIAlertAction`, `UIButton`, `UICollectionView`, `UIPanGestureRecognizer`, `UIScrollView`, `UISegmentedControl`, `UISlider`, `UISwipeGestureRecognizer`, `UISwitch`, `UITapGestureRecognizer`, `UIActivityIndicatorView`, `UIAlertController`, `UICollectionViewCell`, `UICollectionViewFlowLayout`, `UIImpactFeedbackGenerator`, `UISceneConfiguration`, `UISceneConnectionOptions`, `UISceneSession`, `UIStackView`, `UITabBarController`, `UITabBarItem`, `UIWindowScene`, `UIBarButtonItem`, `UICollectionViewController`, `UIFont`, `UILayoutGuide`

### C functions

| function | samples | in UIKit binary |
|---|---|---|
| `UIEdgeInsetsMake` | 2 | inline in header |
| `UIApplicationMain` | 1 | yes |

### Exported constants (notifications, keys, text styles)

| constant | samples | in UIKit binary |
|---|---|---|
| `UIFontTextStyleHeadline` | 1 | yes |
| `UIKeyboardFrameEndUserInfoKey` | 1 | yes |
| `UIKeyboardWillShowNotification` | 1 | yes |

### Selectors used but implemented nowhere (UIKit exports, AppKit, Foundation)

1 of 158 distinct selectors. Top 60:

| selector | samples | uses |
|---|---|---|
| `systemImageNamed:` | 1 | 1 |

## Reading the ranking: what is left

Every class the samples use is present, so the survey no longer ranks anything. What typical apps
use beyond these samples, in the order this work would take next:

1. **Diffable data sources and cell registrations** (`UICollectionViewDiffableDataSource`,
   `NSDiffableDataSourceSnapshot`, `UICollectionViewCellRegistration`), which most new
   collection-view code uses instead of `cellForItemAtIndexPath:`.
2. **`UIViewPropertyAnimator`** and keyframe animations with real keyframes (keyframes now run as
   one animation to their final values), and `UIView` animations of layer properties.
3. **Orthogonal scrolling sections** in compositional layouts (laid out, not scrolled).
4. **Text selection and the pasteboard** (`UITextInput`), carried over from the second round.
5. **`UIPageViewController`**, **`UISplitViewController`** and the "More" tab of tab bars with more
   than five items.

## Reproduce

```
# in an E2B macbox-uikit sandbox, copy out ~/uikit-out/UIKit.framework/Versions/A/UIKit,
# /usr/libexec/darling/System/Library/Frameworks/{AppKit,Foundation}.framework/Versions/C/*; then locally:
npx -y rea-agents inspect-native-dispatch-metadata ./UIKit --format json > dispatch.json
python3 - <<'PY'   # reduce to uikit-exports.json
import json; r = json.load(open('dispatch.json'))['normalized_result']['result']; out = {}
for c in r['objc_classes']:
    o = out.setdefault(c['name'], {'super': c['super_class'], 'i': [], 'c': []})
    for m in c['methods']: (o['c'] if c['is_meta_class'] or m.get('method_type') == 'class' else o['i']).append(m['selector'])
for c in r['objc_categories']:
    o = out.setdefault(c['class_name'], {'super': None, 'i': [], 'c': []}); o['i'] += c['instance_methods']; o['c'] += c['class_methods']
json.dump(out, open('uikit-exports.json', 'w'), indent=1)
PY
```
