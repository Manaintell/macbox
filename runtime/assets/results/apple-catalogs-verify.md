# car-extract vs `/usr/bin/assetutil --info` on /System/Applications catalogs

Generated on macOS 26.7.1 (assetutil DumpToolVersion 975.2) by `car-extract verify <car> <assetutil.json>`.
Catalogs were read in place; nothing Apple-built is stored in this repository.

**65 catalogs, 24808 assetutil renditions, 24808 car-extract renditions; 65/65 catalogs match with zero unmatched renditions and zero field disagreements.**

Join key: assetutil's `SHA1Digest` is the SHA-256 of the rendition's CSI block; every assetutil entry pairs with exactly one car-extract rendition (multiset equality).

## Field agreement (all catalogs)

| field | agree | disagree | only assetutil | only car-extract |
|---|---:|---:|---:|---:|
| Appearance | 4570 | 0 | 0 | 0 |
| AssetType | 24808 | 0 | 0 | 0 |
| Color components | 1326 | 0 | 0 | 0 |
| Colorspace | 22784 | 0 | 0 | 2 |
| Compression | 19931 | 0 | 0 | 0 |
| DisplayGamut | 342 | 0 | 0 | 0 |
| Encoding | 19391 | 0 | 0 | 0 |
| Icon Index | 709 | 0 | 0 | 0 |
| Idiom | 1982 | 0 | 0 | 0 |
| Name | 24808 | 0 | 0 | 0 |
| NameIdentifier | 23063 | 0 | 0 | 0 |
| Opaque | 19389 | 0 | 2 | 0 |
| PixelHeight | 19389 | 0 | 2 | 0 |
| PixelWidth | 19389 | 0 | 2 | 0 |
| RenditionName | 21460 | 0 | 0 | 0 |
| Scale | 24351 | 0 | 0 | 0 |
| SizeOnDisk | 24808 | 0 | 0 | 0 |
| Sizes | 74 | 0 | 0 | 0 |
| Template Mode | 14799 | 0 | 0 | 0 |

"only assetutil": PixelWidth, PixelHeight and Opaque of the 2 raw JPEG/HEIF renditions. assetutil reads them from inside the JPEG/HEIF stream, and their CSI header says 0x0. "only car-extract": `Colorspace` of the same 2 renditions.

## Per catalog

| catalog | assetutil | car-extract | unmatched | field disagreements | platform | ok |
|---|---:|---:|---:|---:|---|---|
| `/System/Applications/Utilities/Activity Monitor.app` | 59 | 59 | 0 | 0 | macosx | True |
| `/System/Applications/Utilities/AirPort Utility.app` | 31 | 31 | 0 | 0 | macosx | True |
| `/System/Applications/App Store.app` | 362 | 362 | 0 | 0 | macosx | True |
| `/System/Applications/Apps.app` | 49 | 49 | 0 | 0 | macosx | True |
| `/System/Applications/Utilities/Audio MIDI Setup.app` | 255 | 255 | 0 | 0 | macosx | True |
| `/System/Applications/Automator.app` | 83 | 83 | 0 | 0 | macosx | True |
| `/System/Applications/Utilities/Bluetooth File Exchange.app` | 33 | 33 | 0 | 0 | macosx | True |
| `/System/Applications/Books.app` | 203 | 203 | 0 | 0 | macosx-ios | True |
| `/System/Applications/Utilities/Boot Camp Assistant.app` | 34 | 34 | 0 | 0 | macosx | True |
| `/System/Applications/Calculator.app` | 286 | 286 | 0 | 0 | macosx | True |
| `/System/Applications/Calendar.app` | 190 | 190 | 0 | 0 | macosx | True |
| `/System/Applications/Chess.app` | 39 | 39 | 0 | 0 | macosx | True |
| `/System/Applications/Clock.app` | 203 | 203 | 0 | 0 | macosx-ios | True |
| `/System/Applications/Utilities/ColorSync Utility.app` | 36 | 36 | 0 | 0 | macosx | True |
| `/System/Applications/Utilities/Console.app` | 27 | 27 | 0 | 0 | macosx | True |
| `/System/Applications/Contacts.app` | 84 | 84 | 0 | 0 | macosx | True |
| `/System/Applications/Dictionary.app` | 49 | 49 | 0 | 0 | macosx | True |
| `/System/Applications/Utilities/Digital Color Meter.app` | 85 | 85 | 0 | 0 | macosx | True |
| `/System/Applications/Utilities/Disk Utility.app` | 140 | 140 | 0 | 0 | macosx | True |
| `/System/Applications/FaceTime.app` | 90 | 90 | 0 | 0 | macosx-ios | True |
| `/System/Applications/FindMy.app` | 246 | 246 | 0 | 0 | macosx-ios | True |
| `/System/Applications/Font Book.app` | 66 | 66 | 0 | 0 | macosx | True |
| `/System/Applications/Freeform.app` | 1850 | 1850 | 0 | 0 | macosx | True |
| `/System/Applications/Games.app` | 128 | 128 | 0 | 0 | macosx | True |
| `/System/Applications/Utilities/Grapher.app` | 61 | 61 | 0 | 0 | macosx | True |
| `/System/Applications/Home.app` | 84 | 84 | 0 | 0 | macosx-ios | True |
| `/System/Applications/Image Capture.app` | 40 | 40 | 0 | 0 | macosx | True |
| `/System/Applications/Image Playground.app` | 40 | 40 | 0 | 0 | macosx | True |
| `/System/Applications/Journal.app` | 209 | 209 | 0 | 0 | macosx-ios | True |
| `/System/Applications/Utilities/Magnifier.app` | 53 | 53 | 0 | 0 | macosx | True |
| `/System/Applications/Mail.app` | 566 | 566 | 0 | 0 | macosx | True |
| `/System/Applications/Maps.app` | 495 | 495 | 0 | 0 | macosx-ios | True |
| `/System/Applications/Messages.app` | 29 | 29 | 0 | 0 | macosx-ios | True |
| `/System/Applications/Utilities/Migration Assistant.app` | 39 | 39 | 0 | 0 | macosx | True |
| `/System/Applications/Mission Control.app` | 28 | 28 | 0 | 0 | macosx | True |
| `/System/Applications/Music.app` | 7779 | 7779 | 0 | 0 | macosx | True |
| `/System/Applications/News.app` | 74 | 74 | 0 | 0 | macosx-ios | True |
| `/System/Applications/Notes.app` | 182 | 182 | 0 | 0 | macosx | True |
| `/System/Applications/Passwords.app` | 43 | 43 | 0 | 0 | macosx | True |
| `/System/Applications/Phone.app` | 18 | 18 | 0 | 0 | macosx-ios | True |
| `/System/Applications/Photo Booth.app` | 67 | 67 | 0 | 0 | macosx | True |
| `/System/Applications/Photos.app` | 464 | 464 | 0 | 0 | macosx | True |
| `/System/Applications/Podcasts.app` | 120 | 120 | 0 | 0 | macosx-ios | True |
| `/System/Applications/Preview.app` | 197 | 197 | 0 | 0 | macosx | True |
| `/System/Applications/Utilities/Print Center.app` | 105 | 105 | 0 | 0 | macosx | True |
| `/System/Applications/QuickTime Player.app` | 58 | 58 | 0 | 0 | macosx | True |
| `/System/Applications/Reminders.app` | 156 | 156 | 0 | 0 | macosx | True |
| `/System/Applications/Utilities/Screen Sharing.app` | 66 | 66 | 0 | 0 | macosx | True |
| `/System/Applications/Utilities/Screenshot.app` | 40 | 40 | 0 | 0 | macosx | True |
| `/System/Applications/Utilities/Script Editor.app` | 39 | 39 | 0 | 0 | macosx | True |
| `/System/Applications/Shortcuts.app` | 46 | 46 | 0 | 0 | macosx | True |
| `/System/Applications/Siri.app` | 35 | 35 | 0 | 0 | macosx | True |
| `/System/Applications/Stickies.app` | 78 | 78 | 0 | 0 | macosx | True |
| `/System/Applications/Stocks.app` | 42 | 42 | 0 | 0 | macosx-ios | True |
| `/System/Applications/Utilities/System Information.app` | 50 | 50 | 0 | 0 | macosx | True |
| `/System/Applications/System Settings.app` | 52 | 52 | 0 | 0 | macosx | True |
| `/System/Applications/TV.app` | 8409 | 8409 | 0 | 0 | macosx | True |
| `/System/Applications/Utilities/Terminal.app` | 21 | 21 | 0 | 0 | macosx | True |
| `/System/Applications/TextEdit.app` | 42 | 42 | 0 | 0 | macosx | True |
| `/System/Applications/Time Machine.app` | 41 | 41 | 0 | 0 | macosx | True |
| `/System/Applications/Tips.app` | 55 | 55 | 0 | 0 | macosx | True |
| `/System/Applications/VoiceMemos.app` | 113 | 113 | 0 | 0 | macosx-ios | True |
| `/System/Applications/Utilities/VoiceOver Utility.app` | 41 | 41 | 0 | 0 | macosx | True |
| `/System/Applications/Weather.app` | 56 | 56 | 0 | 0 | macosx-ios | True |
| `/System/Applications/iPhone Mirroring.app` | 47 | 47 | 0 | 0 | macosx | True |
