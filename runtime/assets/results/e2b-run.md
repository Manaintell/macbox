# E2B run of tests/e2e.sh (final shim and binary)

Sandbox: a fresh `macbox-uikit` template (Ubuntu 24.04.5, Linux 6.1 x86_64, 2 vCPU / 4 GB, Darling debs 0.1.20260609~noble, Darling UIKit HEAD 0f49f030 plus runtime/uikit ext), metadata owner=macbox-assets, killed after the run. car-extract was built there with rustc 1.100.1, and `cargo test --release` passed there (roundtrip_images_and_colors ok). Screenshots are in ../screenshots/.

The log below has the `DRI3`/`Fontconfig` noise removed. In the raw log, the array printed after each shim debug line `macbox-assets: color … (` continues on the following lines.

```text

=== darling: CoreUI / AppKit / UIKit asset-catalog entry points
  -rwxr-xr-x 1 root root 288528 Jun  9  2026 /usr/libexec/darling/System/Library/PrivateFrameworks/CoreUI.framework/Versions/A/CoreUI
  AppKit selectors: +[NSImage imageNamed:] 
  UIKit selectors: 

=== build car-extract
   Compiling car-extract v0.1.0 (/home/user/repo/runtime/assets/car-extract)
    Finished `release` profile [optimized] target(s) in 22.59s
car-extract: usage:

=== build shim with runtime/scripts/mac-cc
-rwxr-xr-x 1 user user 43728 Dec 10 15:38 /home/user/assets-e2e/work/libmacbox_assets.dylib

=== test catalogs (car-extract writer)
{"dir":"/home/user/assets-e2e/work/fx","files":10}
{"bytes":30760,"colors":4,"images":8}
{"bytes":30728,"colors":4,"images":8}
  renditions in ios.car: 12

=== build test apps
/home/user/assets-e2e/work/AppKitAssets
/home/user/assets-e2e/work/UIKitAssets

=== appkit 0-car: Assets.car only
--- appkit-0-car (window 2097156)
PROBE respondsTo +[NSImage imageNamed:]=1 +[NSColor colorNamed:]=0 +[NSColor colorNamed:bundle:]=0
PROBE appearance env=(unset) bundle=/Volumes/SystemRoot/home/user/assets-e2e/work/AppKitAssets.mac.app
PROBE NSImage imageNamed:Logo -> nil
PROBE NSImage imageNamed:Badge -> nil
PROBE NSImage imageNamed:Glyph -> nil
PROBE NSImage imageNamed:Device -> nil
PROBE NSColor colorNamed:BrandColor -> unsupported (no selector)
PROBE NSColor colorNamed:WideColor -> unsupported (no selector)
PROBE NSColor colorNamed:InkColor -> unsupported (no selector)

=== appkit install-time conversion: car-extract extract
{"colors":4,"data":0,"failed":0,"failures":[],"images":8,"loose":8,"renditions":12,"skipped":{},"vectors":0}
  /home/user/assets-e2e/work/AppKitAssets.mac.app/Contents/Resources:
  Assets.car
  Badge@2x.png
  Device@2x.png
  Device@2x~ipad.png
  Device@2x~iphone.png
  Glyph@2x.png
  Logo.png
  Logo@2x.png
  Logo@3x.png
  macbox-assets
  
  /home/user/assets-e2e/work/AppKitAssets.mac.app/Contents/Resources/macbox-assets:
  colors.json
  img
  index.plist
  manifest.json
--- appkit-1-loose (window 2097156)
PROBE respondsTo +[NSImage imageNamed:]=1 +[NSColor colorNamed:]=0 +[NSColor colorNamed:bundle:]=0
PROBE appearance env=(unset) bundle=/Volumes/SystemRoot/home/user/assets-e2e/work/AppKitAssets.mac.app
PROBE NSImage imageNamed:Logo -> found size=48x48 reps=1 template=0
PROBE NSImage imageNamed:Badge -> nil
PROBE NSImage imageNamed:Glyph -> nil
PROBE NSImage imageNamed:Device -> nil
PROBE NSColor colorNamed:BrandColor -> unsupported (no selector)
PROBE NSColor colorNamed:WideColor -> unsupported (no selector)
PROBE NSColor colorNamed:InkColor -> unsupported (no selector)
--- appkit-2-shim (window 2097156)
macbox-assets: wrapped +[NSImage imageNamed:]
macbox-assets: added +[NSColor colorNamed:]
macbox-assets: added +[NSColor colorNamed:bundle:]
macbox-assets: added +[UIImage imageNamed:]
macbox-assets: added +[UIImage imageNamed:inBundle:compatibleWithTraitCollection:]
macbox-assets: added +[UIColor colorNamed:]
macbox-assets: added +[UIColor colorNamed:inBundle:compatibleWithTraitCollection:]
macbox-assets: index /Volumes/SystemRoot/home/user/assets-e2e/work/AppKitAssets.mac.app/Contents/Resources/macbox-assets/index.plist: loaded
PROBE respondsTo +[NSImage imageNamed:]=1 +[NSColor colorNamed:]=1 +[NSColor colorNamed:bundle:]=1
PROBE appearance env=(unset) bundle=/Volumes/SystemRoot/home/user/assets-e2e/work/AppKitAssets.mac.app
PROBE NSImage imageNamed:Logo -> found size=48x48 reps=1 template=0
macbox-assets: NSImage Badge -> macbox-assets/img/any/Badge@2x.png (any)
PROBE NSImage imageNamed:Badge -> found size=40x40 reps=1 template=0
macbox-assets: NSImage Glyph -> macbox-assets/img/any/Glyph@2x.png (any)
PROBE NSImage imageNamed:Glyph -> found size=32x32 reps=1 template=1
macbox-assets: NSImage Device -> macbox-assets/img/any/Device@2x~iphone.png (any)
PROBE NSImage imageNamed:Device -> found size=40x40 reps=1 template=0
macbox-assets: color BrandColor -> any (
PROBE NSColor colorNamed:BrandColor -> 0.100 0.450 0.900 1.000 (NSColor_CGColor)
macbox-assets: color WideColor -> any (
PROBE NSColor colorNamed:WideColor -> 1.000 0.000 0.000 1.000 (NSColor_CGColor)
macbox-assets: color InkColor -> any (
PROBE NSColor colorNamed:InkColor -> 0.200 0.200 0.200 1.000 (NSColor_CGColor)
--- appkit-3-shim-dark (window 2097156)
macbox-assets: wrapped +[NSImage imageNamed:]
macbox-assets: added +[NSColor colorNamed:]
macbox-assets: added +[NSColor colorNamed:bundle:]
macbox-assets: added +[UIImage imageNamed:]
macbox-assets: added +[UIImage imageNamed:inBundle:compatibleWithTraitCollection:]
macbox-assets: added +[UIColor colorNamed:]
macbox-assets: added +[UIColor colorNamed:inBundle:compatibleWithTraitCollection:]
macbox-assets: index /Volumes/SystemRoot/home/user/assets-e2e/work/AppKitAssets.mac.app/Contents/Resources/macbox-assets/index.plist: loaded
PROBE respondsTo +[NSImage imageNamed:]=1 +[NSColor colorNamed:]=1 +[NSColor colorNamed:bundle:]=1
PROBE appearance env=dark bundle=/Volumes/SystemRoot/home/user/assets-e2e/work/AppKitAssets.mac.app
PROBE NSImage imageNamed:Logo -> found size=48x48 reps=1 template=0
macbox-assets: NSImage Badge -> macbox-assets/img/dark/Badge@2x.png (dark)
PROBE NSImage imageNamed:Badge -> found size=40x40 reps=1 template=0
macbox-assets: NSImage Glyph -> macbox-assets/img/any/Glyph@2x.png (any)
PROBE NSImage imageNamed:Glyph -> found size=32x32 reps=1 template=1
macbox-assets: NSImage Device -> macbox-assets/img/any/Device@2x~iphone.png (any)
PROBE NSImage imageNamed:Device -> found size=40x40 reps=1 template=0
macbox-assets: color BrandColor -> dark (
PROBE NSColor colorNamed:BrandColor -> 1.000 0.620 0.040 1.000 (NSColor_CGColor)
macbox-assets: color WideColor -> any (
PROBE NSColor colorNamed:WideColor -> 1.000 0.000 0.000 1.000 (NSColor_CGColor)
macbox-assets: color InkColor -> any (
PROBE NSColor colorNamed:InkColor -> 0.200 0.200 0.200 1.000 (NSColor_CGColor)

=== uikit 0-car: Assets.car only
--- uikit-0-car (window 2097154)
PROBE respondsTo +[UIImage imageNamed:]=0 +[UIColor colorNamed:]=0
PROBE UIImage imageNamed:Logo -> unsupported (no selector)
PROBE UIImage imageNamed:Badge -> unsupported (no selector)
PROBE UIImage imageNamed:Device -> unsupported (no selector)
PROBE UIImage imageNamed:Glyph -> unsupported (no selector)
PROBE UIColor colorNamed:BrandColor -> unsupported (no selector)
PROBE UIColor colorNamed:WideColor -> unsupported (no selector)
PROBE UIColor colorNamed:InkColor -> unsupported (no selector)

=== uikit install-time conversion: car-extract extract
{"colors":4,"data":0,"failed":0,"failures":[],"images":8,"loose":8,"renditions":12,"skipped":{},"vectors":0}
  /home/user/assets-e2e/work/UIKitAssets.app:
  Assets.car
  Badge@2x.png
  Device@2x.png
  Device@2x~ipad.png
  Device@2x~iphone.png
  Glyph@2x.png
  Info.plist
  Logo.png
  Logo@2x.png
  Logo@3x.png
  UIKitAssets
  macbox-assets
  
  /home/user/assets-e2e/work/UIKitAssets.app/macbox-assets:
  colors.json
  img
  index.plist
  manifest.json
--- uikit-1-loose (window 2097154)
PROBE respondsTo +[UIImage imageNamed:]=0 +[UIColor colorNamed:]=0
PROBE UIImage imageNamed:Logo -> unsupported (no selector)
PROBE UIImage imageNamed:Badge -> unsupported (no selector)
PROBE UIImage imageNamed:Device -> unsupported (no selector)
PROBE UIImage imageNamed:Glyph -> unsupported (no selector)
PROBE UIColor colorNamed:BrandColor -> unsupported (no selector)
PROBE UIColor colorNamed:WideColor -> unsupported (no selector)
PROBE UIColor colorNamed:InkColor -> unsupported (no selector)
--- uikit-2-shim (window 2097154)
macbox-assets: wrapped +[NSImage imageNamed:]
macbox-assets: added +[NSColor colorNamed:]
macbox-assets: added +[NSColor colorNamed:bundle:]
macbox-assets: added +[UIImage imageNamed:]
macbox-assets: added +[UIImage imageNamed:inBundle:compatibleWithTraitCollection:]
macbox-assets: added +[UIColor colorNamed:]
macbox-assets: added +[UIColor colorNamed:inBundle:compatibleWithTraitCollection:]
macbox-assets: index /Volumes/SystemRoot/home/user/assets-e2e/work/UIKitAssets.app/macbox-assets/index.plist: loaded
PROBE respondsTo +[UIImage imageNamed:]=1 +[UIColor colorNamed:]=1
macbox-assets: UIImage Logo -> macbox-assets/img/any/Logo.png (any, 1x)
PROBE UIImage imageNamed:Logo -> found size=48x48 scale=1
macbox-assets: UIImage Badge -> macbox-assets/img/any/Badge@2x.png (any, 2x)
PROBE UIImage imageNamed:Badge -> found size=40x40 scale=2
macbox-assets: UIImage Device -> macbox-assets/img/any/Device@2x~iphone.png (any, 2x)
PROBE UIImage imageNamed:Device -> found size=40x40 scale=2
macbox-assets: UIImage Glyph -> macbox-assets/img/any/Glyph@2x.png (any, 2x)
PROBE UIImage imageNamed:Glyph -> found size=32x32 scale=2
macbox-assets: color BrandColor -> any (
PROBE UIColor colorNamed:BrandColor -> 0.100 0.450 0.900 1.000
macbox-assets: color WideColor -> any (
PROBE UIColor colorNamed:WideColor -> 1.000 0.000 0.000 1.000
macbox-assets: color InkColor -> any (
PROBE UIColor colorNamed:InkColor -> 0.200 0.200 0.200 1.000
--- uikit-3-shim-dark (window 2097154)
macbox-assets: wrapped +[NSImage imageNamed:]
macbox-assets: added +[NSColor colorNamed:]
macbox-assets: added +[NSColor colorNamed:bundle:]
macbox-assets: added +[UIImage imageNamed:]
macbox-assets: added +[UIImage imageNamed:inBundle:compatibleWithTraitCollection:]
macbox-assets: added +[UIColor colorNamed:]
macbox-assets: added +[UIColor colorNamed:inBundle:compatibleWithTraitCollection:]
macbox-assets: index /Volumes/SystemRoot/home/user/assets-e2e/work/UIKitAssets.app/macbox-assets/index.plist: loaded
PROBE respondsTo +[UIImage imageNamed:]=1 +[UIColor colorNamed:]=1
macbox-assets: UIImage Logo -> macbox-assets/img/any/Logo.png (any, 1x)
PROBE UIImage imageNamed:Logo -> found size=48x48 scale=1
macbox-assets: UIImage Badge -> macbox-assets/img/dark/Badge@2x.png (dark, 2x)
PROBE UIImage imageNamed:Badge -> found size=40x40 scale=2
macbox-assets: UIImage Device -> macbox-assets/img/any/Device@2x~iphone.png (any, 2x)
PROBE UIImage imageNamed:Device -> found size=40x40 scale=2
macbox-assets: UIImage Glyph -> macbox-assets/img/any/Glyph@2x.png (any, 2x)
PROBE UIImage imageNamed:Glyph -> found size=32x32 scale=2
macbox-assets: color BrandColor -> dark (
PROBE UIColor colorNamed:BrandColor -> 1.000 0.620 0.040 1.000
macbox-assets: color WideColor -> any (
PROBE UIColor colorNamed:WideColor -> 1.000 0.000 0.000 1.000
macbox-assets: color InkColor -> any (
PROBE UIColor colorNamed:InkColor -> 0.200 0.200 0.200 1.000

=== done: /home/user/assets-e2e
total 56
drwxr-xr-x 2 user user 4096 Dec 10 15:39 .
drwxr-xr-x 5 user user 4096 Dec 10 15:37 ..
-rw-r--r-- 1 user user 3430 Dec 10 15:38 appkit-0-car.png
-rw-r--r-- 1 user user 3565 Dec 10 15:38 appkit-1-loose.png
-rw-r--r-- 1 user user 3675 Dec 10 15:38 appkit-2-shim.png
-rw-r--r-- 1 user user 3675 Dec 10 15:38 appkit-3-shim-dark.png
-rw-r--r-- 1 user user 3845 Dec 10 15:39 uikit-0-car.png
-rw-r--r-- 1 user user 3845 Dec 10 15:39 uikit-1-loose.png
-rw-r--r-- 1 user user 9596 Dec 10 15:39 uikit-2-shim.png
-rw-r--r-- 1 user user 9532 Dec 10 15:39 uikit-3-shim-dark.png
```
