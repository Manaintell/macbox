# UIKit API coverage of the macbox runtime

This file answers one question: which UIKit API do typical apps call that the runtime does not
have yet? The UIKit measured is the one built by `build-uikit.sh`: Darling HEAD `0f49f030` plus
`ext/` and `compat/`, binary sha256 `4cddb39c0dcebd62...`.

## How it was measured

1. **What the framework exports.** Run
   `rea inspect-native-dispatch-metadata <uikit-out>/UIKit.framework/Versions/A/UIKit --format json`
   (rea 6.7.0, provider `native-macos` `apple-metadata-reader-1`).
   - It decoded 70 `class_t` records (35 classes plus their metaclasses), 8 categories and 390
     methods.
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

   They are not compiled; they are the input to the scan in step 3.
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

| class | superclass | instance methods | class methods |
|---|---|---|---|
| `DarlingUIControlAction` | NSObject | 1 | 0 |
| `MBNibArchiveDecoder` | NSCoder | 31 | 0 |
| `MacboxBoldSystemFontFix` | NSObject | 0 | 1 |
| `MacboxLaunchActivation` | NSObject | 0 | 3 |
| `MacboxMainStoryboard` | NSObject | 0 | 3 |
| `NSBundle` | (category) | 1 | 0 |
| `NSCollectionLayoutDimension` | NSObject | 8 | 4 |
| `NSCollectionLayoutEdgeSpacing` | NSObject | 8 | 1 |
| `NSCollectionLayoutSize` | NSObject | 6 | 1 |
| `NSCollectionLayoutSpacing` | NSObject | 6 | 2 |
| `NSScreen` | (category) | 1 | 0 |
| `NSView` | (category) | 2 | 0 |
| `UIAlertAction` | NSObject | 3 | 1 |
| `UIAlertController` | UIViewController | 7 | 1 |
| `UIApplication` | UIResponder | 11 | 1 |
| `UIBitmapImageContextFrame` | NSObject | 4 | 0 |
| `UIButton` | UIControl | 9 | 1 |
| `UIColor` | NSObject | 16 | 9 |
| `UIControl` | UIView | 25 | 0 |
| `UIDevice` | NSObject | 11 | 1 |
| `UIEvent` | NSObject | 7 | 0 |
| `UIFont` | NSObject | 6 | 3 |
| `UIImage` | NSObject | 9 | 2 |
| `UILabel` | UIView | 13 | 0 |
| `UINib` | NSObject | 2 | 2 |
| `UIProxyObject` | NSObject | 3 | 0 |
| `UIResponder` | NSObject | 13 | 0 |
| `UIRuntimeEventConnection` | UIRuntimeOutletConnection | 2 | 0 |
| `UIRuntimeOutletConnection` | NSObject | 7 | 0 |
| `UISceneConfiguration` | NSObject | 10 | 1 |
| `UIScreen` | NSObject | 5 | 2 |
| `UIScrollView` | UIView | 40 | 0 |
| `UIStoryboard` | NSObject | 3 | 1 |
| `UITouch` | NSObject | 13 | 0 |
| `UIView` | NSView | 38 | 0 |
| `UIViewController` | UIResponder | 14 | 1 |
| `UIWindow` | UIView | 10 | 0 |
| `UIWindowScene` | NSObject | 4 | 0 |

`(category)` rows are categories on classes from other images: NSBundle (`loadNibNamed:`),
NSScreen (compat) and NSView (compat `alphaValue`). The categories that the extension adds to
upstream classes are counted in those classes' rows: UIView touch, UIControl tracking, UIButton
drawing, UIResponder touches and UIViewController nib.

## Ranked report

Samples: 6 files (01_todo_list.m, 02_login_form.m, 03_gallery.m, 04_settings.m, 05_animation_gestures.m, 06_scene_app.m).

UIKit classes referenced: 42; present in the macbox UIKit: 16; missing: 26.

### Missing classes (ranked by number of samples, then uses)

| # | class | samples | uses |
|---|---|---|---|
| 1 | `UINavigationController` | 3 | 5 |
| 2 | `UITableView` | 2 | 8 |
| 3 | `UITableViewCell` | 2 | 6 |
| 4 | `UITextField` | 2 | 5 |
| 5 | `UITableViewController` | 2 | 2 |
| 6 | `UIImageView` | 1 | 4 |
| 7 | `UIScene` | 1 | 4 |
| 8 | `UICollectionView` | 1 | 3 |
| 9 | `UIPanGestureRecognizer` | 1 | 3 |
| 10 | `UISegmentedControl` | 1 | 3 |
| 11 | `UISlider` | 1 | 3 |
| 12 | `UISwipeGestureRecognizer` | 1 | 3 |
| 13 | `UISwitch` | 1 | 3 |
| 14 | `UITapGestureRecognizer` | 1 | 3 |
| 15 | `UIActivityIndicatorView` | 1 | 2 |
| 16 | `UICollectionViewCell` | 1 | 2 |
| 17 | `UICollectionViewFlowLayout` | 1 | 2 |
| 18 | `UIImpactFeedbackGenerator` | 1 | 2 |
| 19 | `UISceneConnectionOptions` | 1 | 2 |
| 20 | `UISceneSession` | 1 | 2 |
| 21 | `UIStackView` | 1 | 2 |
| 22 | `UITabBarController` | 1 | 2 |
| 23 | `UITabBarItem` | 1 | 2 |
| 24 | `UIBarButtonItem` | 1 | 1 |
| 25 | `UICollectionViewController` | 1 | 1 |
| 26 | `UILayoutGuide` | 1 | 1 |

### Present classes

`UIViewController`, `UIColor`, `UIWindow`, `UIApplication`, `UIResponder`, `UIView`, `UILabel`, `UIImage`, `UIScreen`, `UIAlertAction`, `UIButton`, `UIScrollView`, `UIAlertController`, `UISceneConfiguration`, `UIWindowScene`, `UIFont`

### C functions

| function | samples | in UIKit binary |
|---|---|---|
| `UIEdgeInsetsMake` | 2 | inline in header |
| `UIApplicationMain` | 1 | yes |

### Exported constants (notifications, keys, text styles)

| constant | samples | in UIKit binary |
|---|---|---|
| `UIFontTextStyleHeadline` | 1 | **no** |
| `UIKeyboardFrameEndUserInfoKey` | 1 | **no** |
| `UIKeyboardWillShowNotification` | 1 | yes |

### Selectors used but implemented nowhere (UIKit exports, AppKit.bin, Foundation.bin)

91 of 158 distinct selectors. Top 60:

| selector | samples | uses |
|---|---|---|
| `initWithRootViewController:` | 3 | 4 |
| `initWithStyle:` | 3 | 3 |
| `centerYAnchor` | 2 | 4 |
| `constraintEqualToAnchor:` | 2 | 3 |
| `setPlaceholder:` | 2 | 3 |
| `navigationController` | 2 | 2 |
| `pushViewController:animated:` | 2 | 2 |
| `safeAreaLayoutGuide` | 2 | 2 |
| `systemBackgroundColor` | 2 | 2 |
| `textLabel` | 2 | 2 |
| `addGestureRecognizer:` | 1 | 3 |
| `initWithTarget:action:` | 1 | 3 |
| `centerXAnchor` | 1 | 2 |
| `constraintEqualToAnchor:constant:` | 1 | 2 |
| `leadingAnchor` | 1 | 2 |
| `navigationItem` | 1 | 2 |
| `setActive:` | 1 | 2 |
| `setBorderStyle:` | 1 | 2 |
| `setTabBarItem:` | 1 | 2 |
| `trailingAnchor` | 1 | 2 |
| `activateConstraints:` | 1 | 1 |
| `addTextFieldWithConfigurationHandler:` | 1 | 1 |
| `animateWithDuration:animations:` | 1 | 1 |
| `animateWithDuration:delay:usingSpringWithDamping:initialSpringVelocity:options:animations:completion:` | 1 | 1 |
| `constraintEqualToConstant:` | 1 | 1 |
| `deleteRowsAtIndexPaths:withRowAnimation:` | 1 | 1 |
| `dequeueReusableCellWithIdentifier:forIndexPath:` | 1 | 1 |
| `dequeueReusableCellWithReuseIdentifier:forIndexPath:` | 1 | 1 |
| `deselectRowAtIndexPath:animated:` | 1 | 1 |
| `dismissViewControllerAnimated:completion:` | 1 | 1 |
| `editButtonItem` | 1 | 1 |
| `heightAnchor` | 1 | 1 |
| `impactOccurred` | 1 | 1 |
| `initWithActivityIndicatorStyle:` | 1 | 1 |
| `initWithArrangedSubviews:` | 1 | 1 |
| `initWithBarButtonSystemItem:target:action:` | 1 | 1 |
| `initWithCollectionViewLayout:` | 1 | 1 |
| `initWithImage:` | 1 | 1 |
| `initWithItems:` | 1 | 1 |
| `initWithStyle:reuseIdentifier:` | 1 | 1 |
| `initWithTabBarSystemItem:tag:` | 1 | 1 |
| `initWithTitle:image:tag:` | 1 | 1 |
| `initWithWindowScene:` | 1 | 1 |
| `isOn` | 1 | 1 |
| `layoutFrame` | 1 | 1 |
| `preferredFontForTextStyle:` | 1 | 1 |
| `presentViewController:animated:completion:` | 1 | 1 |
| `registerClass:forCellReuseIdentifier:` | 1 | 1 |
| `registerClass:forCellWithReuseIdentifier:` | 1 | 1 |
| `selectedSegmentIndex` | 1 | 1 |
| `setAccessoryType:` | 1 | 1 |
| `setAdditionalSafeAreaInsets:` | 1 | 1 |
| `setAdjustsFontForContentSizeCategory:` | 1 | 1 |
| `setAutocapitalizationType:` | 1 | 1 |
| `setAxis:` | 1 | 1 |
| `setContentMode:` | 1 | 1 |
| `setDirection:` | 1 | 1 |
| `setHidesWhenStopped:` | 1 | 1 |
| `setItemSize:` | 1 | 1 |
| `setItems:` | 1 | 1 |


## Reading the ranking: what to build next

**1. Navigation and lists.** `UINavigationController`, `UITableView`, `UITableViewCell` and
`UITableViewController` appear in half the samples. With `UIBarButtonItem`, `navigationItem`
and `pushViewController:animated:`, this set is the biggest unblocker. A first
`UITableView` can be built on our `UIScrollView` with reusable cell views.

**2. Text input: `UITextField`.** The plan is to back it with an NSTextField subview. Keyboard
input already reaches AppKit views through X11. It also needs the `UIKeyboardFrameEndUserInfoKey`
constant, which is missing.

**3. Auto Layout anchors.** `translatesAutoresizingMaskIntoConstraints`, the `*Anchor` methods,
`NSLayoutConstraint activateConstraints:` and `safeAreaLayoutGuide` appear in 3 of 6 samples. It
was not checked whether Darling's AppKit (Cocotron) has a usable constraint solver. That is the
first question to answer before implementing them.

**4. Gestures.** `UITapGestureRecognizer`, `UIPanGestureRecognizer` and
`UISwipeGestureRecognizer` can sit directly on the UITouch stream that
`ext/MacboxUIKitTouch.m` now produces.

**5. Standard controls.** These are `UISwitch`, `UISlider`, `UISegmentedControl`,
`UIActivityIndicatorView` and `UIImageView`. Each is a small UIControl or UIView subclass now
that tracking and `UIControlEventValueChanged` dispatch exist.

**6. Scene lifecycle.** `UIScene`, `UISceneSession`, `UISceneConnectionOptions` and
`UIWindow initWithWindowScene:` matter because every new Xcode template uses them.

**7. Presentation and animation.** These are `presentViewController:animated:completion:` and
`dismissViewControllerAnimated:completion:`, plus `UIView animateWithDuration:...`. A first
version can apply the final state immediately.

**8. Smaller gaps.** `UIFont preferredFontForTextStyle:` with the `UIFontTextStyle*` constants,
the dynamic system colours (`systemBackgroundColor`, `systemBlueColor`, ...),
`UIImpactFeedbackGenerator` (a no-op is fine), `UICollectionView` with
`UICollectionViewFlowLayout`, and `UITabBarController` with `UITabBarItem`.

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
