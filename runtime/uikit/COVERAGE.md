# UIKit API coverage of the macbox runtime

This file answers one question: which UIKit API do typical apps call that the runtime does not
have yet? The UIKit measured is the one built by `build-uikit.sh`: Darling HEAD `0f49f030` plus
`ext/` and `compat/`. The numbers below are for the build with the second round of `ext/`
(navigation, tables, text input, images, gestures, Auto Layout, alerts and controls), measured
on 2026-12-10.

## Before and after

| measure | before (first `ext/`) | after (this `ext/`) |
|---|---|---|
| UIKit binary | 225,320 bytes, 35 classes (sha256 `4cddb39c...`) | 820,744 bytes, 95 classes (sha256 `3cdcecb3...`) |
| rea `class_t` records / categories / methods | 70 / 8 / 390 | 190 / 29 / 1,604 |
| UIKit classes the six samples reference | 42 | 42 |
| ... present in the macbox UIKit | 16 | **33** |
| ... missing | 26 | **9** (collection view, scene, tab bar) |
| selectors the samples send that nothing implements | 91 of 158 | **13 of 158** |
| constants the samples use that are missing | 2 of 3 | **0 of 3** |
| samples that compile and link unmodified (except `main`: they are fragments) | not measured | **3 of 6** |

The samples were not compiled for the first ranking. Now `01_todo_list.m`, `02_login_form.m` and
`05_animation_gestures.m` compile and link with the only error being the missing `_main`; the
three that do not compile need `UICollectionView` (`03_gallery.m`), `UITabBarController`
(`04_settings.m`) and the `UIScene` lifecycle (`06_scene_app.m`). Compile check:
`build-app.sh -o /tmp/x tests/coverage/samples/NN_*.m` in a `macbox-uikit` sandbox.

## How it was measured

1. **What the framework exports.** Run
   `rea inspect-native-dispatch-metadata <uikit-out>/UIKit.framework/Versions/A/UIKit --format json`
   (rea 6.7.0, provider `native-macos` `apple-metadata-reader-1`).
   - It decoded 190 `class_t` records (95 classes plus their metaclasses), 29 categories and
     1,604 methods.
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
(`row`/`section`), `NSValue` (geometry), `NSBundle` (nib loading), `NSScreen` and `NSView`
(compat). Categories that the extension adds to upstream
UIKit classes are counted in those classes' rows.

| class | superclass | instance methods | class methods |
|---|---|---|---|
| `CALayer` | (category) | 24 | 0 |
| `DarlingUIControlAction` | NSObject | 1 | 0 |
| `MacboxBoldSystemFontFix` | NSObject | 0 | 1 |
| `MacboxLaunchActivation` | NSObject | 0 | 3 |
| `MacboxMainStoryboard` | NSObject | 0 | 3 |
| `MBAlertButton` | UIControl | 8 | 0 |
| `MBAlertExtra` | NSObject | 1 | 0 |
| `MBAlertView` | UIView | 17 | 0 |
| `MBAnchorState` | NSObject | 1 | 0 |
| `MBBarButton` | UIControl | 11 | 0 |
| `MBButtonState` | NSObject | 1 | 0 |
| `MBButtonTitleLabel` | UILabel | 7 | 0 |
| `MBConstraintState` | NSObject | 1 | 0 |
| `MBCrashReport` | NSObject | 0 | 1 |
| `MBLabelState` | NSObject | 2 | 0 |
| `MBLayerStyle` | NSObject | 3 | 0 |
| `MBNavView` | UIView | 4 | 0 |
| `MBNibArchiveDecoder` | NSCoder | 31 | 0 |
| `MBRowControl` | UIControl | 10 | 0 |
| `MBRunner` | NSObject | 0 | 2 |
| `MBScreenSize` | NSObject | 0 | 1 |
| `MBSectionInfo` | NSObject | 4 | 0 |
| `MBTargetAction` | NSObject | 1 | 0 |
| `MBTextHooks` | NSObject | 0 | 1 |
| `MBTrackingTicker` | NSObject | 0 | 1 |
| `MBVCState` | NSObject | 2 | 0 |
| `MBViewBackgroundHook` | NSObject | 0 | 1 |
| `MBViewState` | NSObject | 2 | 0 |
| `MBWindowHooks` | NSObject | 0 | 1 |
| `NSBundle` | (category) | 1 | 0 |
| `NSCollectionLayoutDimension` | NSObject | 8 | 4 |
| `NSCollectionLayoutEdgeSpacing` | NSObject | 8 | 1 |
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
| `UIActivityIndicatorView` | UIView | 14 | 0 |
| `UIAlertAction` | NSObject | 5 | 1 |
| `UIAlertController` | UIViewController | 11 | 1 |
| `UIApplication` | UIResponder | 18 | 1 |
| `UIBarButtonItem` | UIBarItem | 21 | 2 |
| `UIBarItem` | NSObject | 9 | 0 |
| `UIBitmapImageContextFrame` | NSObject | 4 | 0 |
| `UIButton` | UIControl | 18 | 3 |
| `UIColor` | NSObject | 16 | 55 |
| `UIContextualAction` | NSObject | 9 | 1 |
| `UIControl` | UIView | 25 | 0 |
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
| `UINavigationController` | UIViewController | 34 | 0 |
| `UINavigationItem` | NSObject | 38 | 0 |
| `UINib` | NSObject | 2 | 2 |
| `UINotificationFeedbackGenerator` | UIFeedbackGenerator | 1 | 0 |
| `UIPanGestureRecognizer` | UIGestureRecognizer | 13 | 0 |
| `UIPinchGestureRecognizer` | UIGestureRecognizer | 4 | 0 |
| `UIProgressView` | UIView | 13 | 0 |
| `UIProxyObject` | NSObject | 3 | 0 |
| `UIResponder` | NSObject | 13 | 0 |
| `UIRotationGestureRecognizer` | UIGestureRecognizer | 4 | 0 |
| `UIRuntimeEventConnection` | UIRuntimeOutletConnection | 2 | 0 |
| `UIRuntimeOutletConnection` | NSObject | 7 | 0 |
| `UISceneConfiguration` | NSObject | 10 | 1 |
| `UIScreen` | NSObject | 5 | 2 |
| `UIScreenEdgePanGestureRecognizer` | UIPanGestureRecognizer | 3 | 0 |
| `UIScrollView` | UIView | 40 | 0 |
| `UISegmentedControl` | UIControl | 23 | 0 |
| `UISelectionFeedbackGenerator` | UIFeedbackGenerator | 1 | 0 |
| `UISlider` | UIControl | 25 | 0 |
| `UIStackView` | UIView | 23 | 0 |
| `UIStepper` | UIControl | 18 | 0 |
| `UIStoryboard` | NSObject | 3 | 1 |
| `UISwipeActionsConfiguration` | NSObject | 4 | 1 |
| `UISwipeGestureRecognizer` | UIGestureRecognizer | 9 | 0 |
| `UISwitch` | UIControl | 14 | 0 |
| `UITableView` | UIScrollView | 112 | 0 |
| `UITableViewCell` | UIView | 57 | 0 |
| `UITableViewController` | UIViewController | 15 | 0 |
| `UITableViewHeaderFooterView` | UIView | 9 | 0 |
| `UITapGestureRecognizer` | UIGestureRecognizer | 11 | 0 |
| `UITextField` | UIControl | 86 | 0 |
| `UITextView` | UIScrollView | 50 | 0 |
| `UITouch` | NSObject | 13 | 0 |
| `UIView` | NSView | 116 | 9 |
| `UIViewController` | UIResponder | 68 | 2 |
| `UIWindow` | UIView | 10 | 1 |
| `UIWindowScene` | NSObject | 4 | 0 |

## Ranked report

Samples: 6 files (01_todo_list.m, 02_login_form.m, 03_gallery.m, 04_settings.m, 05_animation_gestures.m, 06_scene_app.m).

UIKit classes referenced: 42; present in the macbox UIKit: 33; missing: 9.

### Missing classes (ranked by number of samples, then uses)

| # | class | samples | uses |
|---|---|---|---|
| 1 | `UIScene` | 1 | 4 |
| 2 | `UICollectionView` | 1 | 3 |
| 3 | `UICollectionViewCell` | 1 | 2 |
| 4 | `UICollectionViewFlowLayout` | 1 | 2 |
| 5 | `UISceneConnectionOptions` | 1 | 2 |
| 6 | `UISceneSession` | 1 | 2 |
| 7 | `UITabBarController` | 1 | 2 |
| 8 | `UITabBarItem` | 1 | 2 |
| 9 | `UICollectionViewController` | 1 | 1 |

### Present classes

`UIViewController`, `UIColor`, `UIWindow`, `UINavigationController`, `UIApplication`, `UIResponder`, `UITableView`, `UITableViewCell`, `UITextField`, `UIView`, `UILabel`, `UIImage`, `UIScreen`, `UITableViewController`, `UIImageView`, `UIAlertAction`, `UIButton`, `UIPanGestureRecognizer`, `UIScrollView`, `UISegmentedControl`, `UISlider`, `UISwipeGestureRecognizer`, `UISwitch`, `UITapGestureRecognizer`, `UIActivityIndicatorView`, `UIAlertController`, `UIImpactFeedbackGenerator`, `UISceneConfiguration`, `UIStackView`, `UIWindowScene`, `UIBarButtonItem`, `UIFont`, `UILayoutGuide`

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

13 of 158 distinct selectors. Top 60:

| selector | samples | uses |
|---|---|---|
| `setTabBarItem:` | 1 | 2 |
| `dequeueReusableCellWithReuseIdentifier:forIndexPath:` | 1 | 1 |
| `initWithCollectionViewLayout:` | 1 | 1 |
| `initWithTabBarSystemItem:tag:` | 1 | 1 |
| `initWithTitle:image:tag:` | 1 | 1 |
| `initWithWindowScene:` | 1 | 1 |
| `registerClass:forCellWithReuseIdentifier:` | 1 | 1 |
| `setItemSize:` | 1 | 1 |
| `setItems:` | 1 | 1 |
| `setMaximumZoomScale:` | 1 | 1 |
| `setMinimumInteritemSpacing:` | 1 | 1 |
| `setMinimumZoomScale:` | 1 | 1 |
| `setSectionInset:` | 1 | 1 |

## Reading the ranking: what to build next

The first ranking (16 of 42 classes present) put navigation, tables, text fields, Auto Layout,
gestures, image views and the standard controls first. Those are now implemented in `ext/` and
exercised by the e2e tests listed in `README.md`. What is left in the samples:

**1. Collection views.** `UICollectionView`, `UICollectionViewCell`, `UICollectionViewFlowLayout`
and `UICollectionViewController` (one sample, 8 uses). A flow layout on the extension's
`UIScrollView` with the same reuse machinery as `UITableView` is the natural next step.

**2. Scene lifecycle.** `UIScene`, `UISceneSession`, `UISceneConnectionOptions`,
`UIWindowSceneDelegate` and `-[UIWindow initWithWindowScene:]` (one sample, 8 uses). Every new
Xcode template uses them, so they matter more than their count suggests.

**3. Tab bars.** `UITabBarController` and `UITabBarItem` (one sample, 4 uses).

**4. Zooming scroll views.** `setMinimumZoomScale:` / `setMaximumZoomScale:` (one sample) are
not implemented. Layer shadows are stored but not drawn.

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
