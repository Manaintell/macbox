# Compiled nibs and storyboards on the macbox UIKit runtime

This file covers two things. First, the container format that `ibtool` writes for compiled
`.nib` files. Second, how `ext/MacboxUIKitNib.m` loads that format into Darling's UIKit.

## How the format was established

- **REA on macOS 26 apps.** `rea decode-interface-builder /System/Applications/TextEdit.app`
  (rea 6.7.0) decoded 3 nibs in place: 122, 372 and 46 objects, with
  `hierarchy_complete: true`.
- **`rea inspect-keyed-archive` refuses these files.** Its message is "Selected file is a compiled
  NIBArchive, not a Foundation plist archive". Modern compiled nibs are not
  `NSKeyedArchiver` plists. They are the binary `NIBArchive` container, which starts with the
  magic bytes `NIBArchive`.
- **Our own reader.** `tools/nibarchive.py` parses all 8 compiled nibs in TextEdit.app on this
  Mac. Its counts are raw archive records, so they differ from REA's.
  - For `DocumentProperties.nib`, `Edit.nib` and `EncodingAccessory.nib`, REA reports 122, 372
    and 46 objects. Those are Interface Builder graph objects.
  - The same files hold 1,332 records in `Edit.nib` and 143 in `EncodingAccessory.nib`. The
    record count includes every NSString, array, number and connector record.
  - Both tools agree on the root structure (`NSIBObjectData`, `NSRoot`, `NSConnections`) and on
    the class names.
- **Apple files stay where they are.** The nibs were read in place. No Apple file was copied into
  the repository.

## The NIBArchive container (format 1, coder version 10)

All integers are little-endian.

```
offset 0   "NIBArchive"                      10 bytes
       10  int32  1                          format version
       14  int32  10                         coder version (10 on every nib inspected)
       18  uint32 objectCount,  objectsOffset
           uint32 keyCount,     keysOffset
           uint32 valueCount,   valuesOffset
           uint32 classCount,   classNamesOffset
```

### Varint

Each byte holds 7 bits of the value, least-significant group first. The high bit is set on the
**last** byte. This is the inverse of LEB128, where the high bit means that another byte follows.

### Tables

| table | record |
|---|---|
| objects | varint classIndex, varint firstValueIndex, varint valueCount. An object's values are contiguous. |
| keys | varint length, UTF-8 bytes |
| values | varint keyIndex, uint8 type, then a payload that depends on the type (next table) |
| class names | varint length (including the NUL), varint fallbackCount, fallbackCount × int32 class indexes, then the name bytes ending in NUL |

### Value types

| type | payload |
|---|---|
| 0 | int8 |
| 1 | int16 |
| 2 | int32 |
| 3 | int64 |
| 4 | true (no payload) |
| 5 | false (no payload) |
| 6 | float32 |
| 7 | float64 |
| 8 | data: varint length + bytes |
| 9 | nil (no payload) |
| 10 | object reference: uint32 index |

### Object graph conventions

These were observed in nibs that ship with macOS. The same encoder writes iOS nibs: even the
AppKit nibs use the key `UINibEncoderEmptyKey`.

- **Root.** Object 0 is the root, of class `NSObject`. In AppKit nibs its keys are
  `IB.objectdata` (a `NSIBObjectData` with `NSRoot`, `NSConnections`, `NSObjectsKeys`, ...) and
  `IB.systemFontUpdateVersion`. In iOS nibs the root holds `UINibTopLevelObjectsKey`,
  `UINibObjectsKey`, `UINibConnectionsKey`, `UINibVisibleWindowsKey` and so on.
- **Strings.** An `NSString` object holds its UTF-8 text in the data value `NS.bytes`.
- **Arrays and sets.** `NSArray`, `NSMutableArray` and `NSMutableSet` hold one value per element,
  each under the key `UINibEncoderEmptyKey`, plus `NSInlinedValue` (false).
- **Numbers and geometry.** `NSNumber` uses `NS.intval`, `NS.dblval` and so on. `NSValue` uses
  `NS.special` (1 point, 2 size, 3 rect) and `NS.pointval`, `NS.sizeval` or `NS.rectval`. These
  are NSString objects in `{{x, y}, {w, h}}` syntax.
- **Views.** AppKit views use `NSFrame`, `NSSubviews`, `NSSuperview`, `NSNextResponder` and
  `NSvFlags`.
- **Connections.** These are `NSNibConnector` and `NSNibOutletConnector` (AppKit), with keys
  `NSSource`, `NSDestination` and `NSLabel`.

## What Darling has

Darling's `UIFoundation.framework` (June 2026 debs) exports `UINibDecoder`, `UINibEncoder` and
`UIDataLooksLikeNibArchive`. Its strings also include `STUB: UINibArchiveIndexFromNumber called`,
so parts of it are stubs. Darling UIKit at `0f49f030` has no `UINib`, no `UIStoryboard` and no
`-initWithNibName:bundle:`. The decoder in this runtime is self-contained and does not depend on
the UIFoundation classes.

## What `ext/MacboxUIKitNib.m` implements

### Classes and methods

- **`UINib`**: `+nibWithNibName:bundle:` and `+nibWithData:bundle:`. A nib can be a file, or a
  directory that holds `runtime.nib` or `*.nib`. Also `-instantiateWithOwner:options:`, with
  `UINibExternalObjects`.
- **Bundle loading**: `-[NSBundle loadNibNamed:owner:options:]`.
- **`UIViewController`**:
  - `-initWithNibName:bundle:`. A nil name falls back to a nib named after the class, as in UIKit.
  - `loadView` is swizzled so that it loads the nib, which must connect the `view` outlet.
  - `nibName`, `nibBundle`, `storyboard`, `isViewLoaded` and `setView:` are added.
- **`UIStoryboard`**: `+storyboardWithName:bundle:`, `-instantiateInitialViewController` and
  `-instantiateViewControllerWithIdentifier:`.
  - It reads `Name.storyboardc/Info.plist` (`UIStoryboardDesignatedEntryPointIdentifier`,
    `UIViewControllerIdentifiersToNibNames`).
  - A view controller with `UINibName` loads its view from that nib inside the `.storyboardc`.
- **Main storyboard**: the Info.plist key `UIMainStoryboardFile` is honoured. The window (the main
  screen's size, whatever size the scene was designed at) is built before
  `-application:didFinishLaunchingWithOptions:`, assigned to the delegate's `window`, and made key
  and visible afterwards. An app with a `UIApplicationSceneManifest` loads its scene's
  `UISceneStoryboardFile` instead (README, "Scenes").

### How objects are decoded

`MBNibArchiveDecoder` is an `NSCoder` with keyed coding.

- **The decoder.** Every archived object of a real class gets `-initWithCoder:` with the decoder
  positioned on that object's values. So `NSView` (Darling's UIView superclass) and user
  subclasses decode as they would under UIKit. The test checks that `NibCustomView` receives
  `-initWithCoder:` and `-awakeFromNib`.
- **Built-in value classes.** These are decoded directly: `NSString`, `NSLocalizableString`,
  `NSArray`, `NSSet`, `NSDictionary`, `NSNumber`, `NSValue`, `NSData` and `NSNull`. `UIColor` uses
  `UIRed`, `UIGreen`, `UIBlue`, `UIAlpha` or `UIWhite`. `UIFont` uses `UIFontName`,
  `UIFontPointSize`, `UISystemFont` and `UIFontTraits`, where bit 2 means bold.
- **Proxies.** A `UIProxyObject` whose `UIProxiedObjectIdentifier` is `IBFilesOwner` is replaced
  by the owner. Other identifiers are looked up in `UINibExternalObjects`.
- **UIKit view keys, applied after `-initWithCoder:`.** Darling's NSView-based UIView does not
  read these keys itself:
  - All views: `UIBounds` + `UICenter` (or `UIFrame`), `UIBackgroundColor`, `UITag`, `UIHidden`,
    `UIAlpha`, `UIClipsToBounds`, `UIUserInteractionDisabled`, `UISubviews`.
  - Labels: `UIText`, `UITextColor`, `UIFont`, `UITextAlignment`.
  - Buttons: `UIButtonStatefulContent` maps a state to `{UITitle, UITitleColor}`.
  - View controllers: `UITitle`, `UINibName`, `UIView`, `UIStoryboardIdentifier`.
- **Connections.**
  - `UIRuntimeOutletConnection` (`UILabel`, `UISource`, `UIDestination`) is applied with KVC
    (`setValue:forKey:`).
  - `UIRuntimeEventConnection` adds `UIEventMask` and becomes
    `-addTarget:action:forControlEvents:`.
- **After connecting.** Every decoded object then gets `-awakeFromNib`, and the windows listed in
  `UINibVisibleWindowsKey` are made visible.

### Where the key names come from

The key names are UIKit's where they are known: the `UINib*Key` root keys, `UIRuntime*Connection`,
`UIProxyObject`, `UIBounds`/`UICenter`, `UIButtonStatefulContent` and so on. No real
Xcode-compiled iOS nib was available to check them against, because nothing from Xcode or the
Apple SDK is downloaded here. Where the exact Apple encoding is unknown, the encoding was chosen
for this runtime and is marked "macbox encoding" in the code:

- the `NSDictionary` layout: alternating key and value under `UINibEncoderEmptyKey`;
- `UIButtonContent` as a dictionary;
- the `UIColor` and `UIFont` component keys.

A real `ibtool` nib will therefore load its object graph, connections and custom classes, but
some property values can be dropped until those keys are checked against real output.

### Not supported

- the legacy keyed-plist nib format (pre-iOS 6);
- Auto Layout constraints;
- segues;
- outlet collections;
- localized strings tables;
- image and asset references;
- `UITableView` and `UICollectionView` prototypes, because the classes do not exist yet (see
  COVERAGE.md).

## Test

`tests/nib-e2e.sh` writes `Hello.nib` and `Main.storyboardc` from scratch with
`tests/make-test-nibs.py`, which drives the `tools/nibarchive.py` encoder. The app is
`apps/uikit_nib.m`, run as a flat iOS `.app` whose Info.plist has `UIMainStoryboardFile`. The test
checks:

- the main window is built from the storyboard;
- the view controller loads its view from the view nib, and its `titleLabel` outlet is connected;
- `initWithNibName:@"Hello"` connects the `view`, `label` and `custom` outlets;
- the custom class `NibCustomView` gets `initWithCoder:` and `awakeFromNib` (tag 42);
- a click on the nib's button fires the `tapped:` action connection.

Result: 5 of 5 checks pass. The screenshot is `screenshots/41-nib-after-tap.png`.
