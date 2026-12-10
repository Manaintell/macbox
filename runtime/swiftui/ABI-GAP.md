# SwiftUI ABI gap: OpenSwiftUI (via Darling) vs the SwiftUI that apps bind

Status: measured on 2026-12-10. Symbol data is in `runtime/swiftui/data/`. The scripts that made it are in
`runtime/swiftui/scripts/`. Each claim has a source in brackets: a file in this directory, a file in a named
upstream checkout at a pinned commit, or a command that was run.

## 1. Answer first

- **Demand.** 34 SwiftUI apps on macOS 26.7.1 import **3,783 distinct `$s7SwiftUI…` symbols**. 55% of them are
  type metadata, descriptors or witness tables, not functions (§2).
- **Supply.** OpenSwiftUI at Darling's base commit, compiled with library evolution, matches by demangled name
  **1,490 of them (39.4%) exactly, 119 more (3.1%) modulo platform-type spelling and 4 modulo foreign-module
  spelling**. Weighted by how many apps import each symbol, that is **61.5%**. For the 375 symbols that 10 or more
  apps import, it is **83.9%** (§3).
- **Module rename.** The module name is not the problem: Darling already compiles OpenSwiftUI as module `SwiftUI`
  with `-module-abi-name SwiftUI` and library evolution. A naive text rename of mangled names is not enough: it
  reproduces only 1,130 of the 1,490 matches, because Swift's word substitutions change. A real compile under the
  new name, which Darling does, is required (§3.2).
- **What is left is real implementation work.** Of the 2,170 missing symbols:
  - 1,216 belong to 322 types OpenSwiftUI does not have at all (`List`, `Section`, `Picker`, `Form`, `ScrollView`,
    `NavigationStack`, `Menu`, toolbars, `AppStorage`, `LazyVGrid`, `Alert`, ...);
  - 710 are members or conformances of types it has: 445 symbols of `View` modifiers (176 modifier names) and 80 of
    `EnvironmentValues` (34 keys);
  - 174 are the AppKit and UIKit hosting and representable types, which a Linux build compiles out, and 6 more are
    Darwin-guarded;
  - 64 are types that Darling's fork adds.
- **The milestone is close.** For a "Hello World + Button + @State counter" app, 53 of the 55 symbols it is expected
  to import are already there. The 2 missing ones are `Button<Text>.init(_: LocalizedStringKey, action:)` (in
  upstream HEAD, not in Darling's pin) and the `@_alwaysEmitIntoClient` target `WindowGroup.init(id:title:lazyContent:)`.
  Estimate: **2–4 days after Darling's SwiftUI.framework builds** (§6).
- **The unmeasured risk is layout.** 624 matched symbols (weight 4,101) belong to 121 types that OpenSwiftUI marks
  `@frozen`. Their field layout must equal Apple's, and nothing here verified that (§4).

## 2. What was measured, and how

### 2.1 The demand side: what SwiftUI apps import

- **Sample.** There were 35 apps in `/System/Applications` and `/System/Applications/Utilities` on the measuring Mac
  (macOS 26.7.1, build 25G241) whose main executable links `SwiftUI.framework` (`otool -L`). 34 of them import
  at least one SwiftUI symbol. Home imports none from its executable. 11 of the 35 are Mac Catalyst apps (they
  link `/System/iOSSupport/.../UIKit`). [`data/apps.tsv`]
- **Extraction.** `dyld_info -arch arm64e -imports <exe>` was run and every entry `(from SwiftUI)` was kept. Only
  import tables were read; no Apple binary was copied. There were 14,948 import entries, 5 of them weak imports, and **3,783 distinct symbols**.
  All of them bind to `SwiftUI`: none binds to `SwiftUICore` by install name, although SwiftUICore exists on macOS 26.
  [`data/apple-swiftui-imports.tsv`]
- **Demangling.** All 3,783 symbols were demangled with `npx rea-agents demangle-swift`, in batches of 250. rea's
  provenance names the tool it runs: `/Library/Developer/CommandLineTools/usr/bin/swift-demangle --compact`.
  [`scripts/demangle.py`]
- **Weight.** The weight of a symbol is the number of apps that import it (1 to 34). 375 symbols are imported by
  10 or more apps and 1,039 by 5 or more.
- **Bias.** These are Apple's own apps, built with the newest SDK. `rea inspect-macho` on Calculator reports
  `platform MACOS, minimum_os 26.7, sdk 26.7`. So the sample over-represents 2025–26 API and includes SPI, for example
  `View.scrollPocketTag_v1(style:)` and `BarMagicPocketStyle`. A third-party app with an older deployment target
  imports older and fewer names.
- **What the sample is not.** It is the macOS SwiftUI ABI, plus the Catalyst (iOS-shaped) subset that runs on
  macOS. iOS-device or simulator SwiftUI was not sampled, because no iOS SDK or app was available.

### 2.2 What kinds of symbol an app imports

The kind is the demangler's descriptor prefix. [`data/apple-swiftui-imports.tsv`, column `kind`]

| Kind | Distinct symbols | What a replacement framework must provide |
|---|---:|---|
| function / initialiser / accessor | 1,699 | the entry point, with the same signature and convention |
| nominal type descriptor (`Mn`) | 533 | a real descriptor. The runtime reads it for generic metadata and for mangled-name lookups |
| type metadata accessor (`Ma`) | 362 | a real metadata accessor that returns metadata with a correct value-witness table (size and alignment) |
| protocol conformance descriptor (`Mc`) | 306 | the same conformance, for example `Button<A> : View` |
| opaque type descriptor (`QOMQ`) | 287 | the `some View` result of a modifier. Its underlying type can differ from Apple's |
| method descriptor (`Tq`) | 151 | every protocol requirement that apps witness (resilient witness tables are keyed by these) |
| enum case (`WC`) | 107 | resilient enum case tags |
| property descriptor (`MV`) | 80 | key paths into SwiftUI types, for example `\EnvironmentValues.font` |
| protocol witness table (`WP`) | 68 | a concrete conformance table, for example `Text : View` |
| type metadata (`N`) | 66 | direct metadata symbols. Layout must match |
| protocol descriptor (`Mp`) | 47 | the protocols apps conform to (View, App, Scene, ViewModifier, Shape, ...) |
| associated type / conformance / base conformance descriptors (`Tl`, `Tn`, `Tb`) | 77 | the associated-type shape of View, App, Scene, ... |

**2,084 of the 3,783 symbols (55%) are metadata or descriptors, not functions.** A stub library that only has
entry points cannot satisfy them. They need the real types, declared with the same generic signatures and
conformances.

### 2.3 Where the weight is

These are the top SwiftUI types by total weight, the sum over symbols of the number of apps.
[`data/apple-swiftui-imports.tsv`, column `group`]

| Group | Weight | Distinct symbols |
|---|---:|---:|
| `View` modifier methods (`View.padding`, `.frame`, `.foregroundStyle`, ...) | 1,617 | 573 |
| `EnvironmentValues` (accessors and key-path descriptors) | 963 | 211 |
| `Font` | 348 | 57 |
| `Text` | 343 | 78 |
| `View` protocol itself (`Mp`, `Tq`, `Tl`, default `_makeView` and similar) | 308 | 12 |
| `Color` | 307 | 43 |
| `NSViewRepresentable` | 256 | 29 |
| `Image` | 237 | 28 |
| `ViewModifier` | 170 | 10 |
| `ModifiedContent` | 169 | 41 |
| `UIViewRepresentable` (Catalyst apps) | 161 | 27 |
| `Edge` | 155 | 19 |
| `State` | 137 | 6 |
| `LocalizedStringKey` | 136 | 14 |
| `Scene` | 125 | 50 |
| `Binding` | 117 | 13 |
| `Button` | 111 | 10 |

The import table also shows three ABI facts that only show up in binaries:

- **`@_alwaysEmitIntoClient` code calls internal names.** No app imports `WindowGroup.init(content:)`. It is inlined
  into the app, which then calls `WindowGroup.init(id: String?, title: Text?, lazyContent: () -> A)` (4 apps). Likewise,
  `Text("Count: \(n)")` binds `LocalizedStringKey.StringInterpolation.appendInterpolation<A: _FormatSpecifiable>(_:specifier:)`
  (9 apps). A replacement framework must export these non-public names under exactly these signatures, and only a
  binary shows them.
- **Underscored types are part of the ABI.** 290 distinct symbols (weight 1,661) belong to `_`-prefixed types such as
  `_PaddingLayout`, `_FrameLayout`, `_FlexFrameLayout`, `_EnvironmentKeyWritingModifier`, `_ConditionalContent` and
  `_VariadicView`. Inlined modifier code builds these directly.
- **Every View conformance imports the same 10 symbols.** These are `View` (`Mp`), `View.Body` (`Tl`, `Tn`), the 4
  method descriptors of `body`, `_makeView`, `_makeViewList` and `_viewListCount`, and the 3 default
  implementations in `extension View`. 29 of the 34 apps import all of them. They are the first gate for any
  SwiftUI app.

### 2.4 The supply side: OpenSwiftUI as Darling builds it

- **Pins.** Darling HEAD `0f49f030` pins `src/external/swift` (darling-swift) at `376a7f98` and
  `src/external/OpenSwiftUI` (darlinghq/OpenSwiftUI, branch `master`) at `275d02c1` [`runtime/ios/PLAN.md:80-84`].
  Both were cloned at those exact commits.
- **Darling's fork** is upstream OpenSwiftUI `0f791a97` (2026-09-20) plus 22 commits
  [darling-swift `overlays/OpenSwiftUI/README.md:11`]. Upstream `main` has moved on to `896071ae` (2026-12-10).
- **Module rename is already done.** darling-swift's `stage/stage-as-swiftui.py` merges the targets
  `OpenSwiftUICore` and `OpenSwiftUI` into one tree. It requalifies `OpenSwiftUI.X` and `OpenSwiftUICore.X` as
  `SwiftUI.X` and compiles the result as module `SwiftUI` with `-module-abi-name SwiftUI` [README.md:54,
  `openswiftui.cmake:349`]. `add_darling_swift_library` always passes `-enable-library-evolution`
  [`overlays/DARLING-CHANGES.md:285`]. Darling commit `OpenSwiftUI/0002` respells hand-written mangled names with
  module `SwiftUI` [README.md:28].
- **macOS only.** It is built for `<arch>-apple-macosx`, and the UIKit shims are excluded: "UIKit is for the iOS
  targets of OpenSwiftUI" [`openswiftui.cmake:132,301-302`]. `UIHostingController` exists in the source only under
  `#if os(iOS) || os(visionOS)` [OpenSwiftUI `Integration/Hosting/UIKit/Controller/UIHostingController.swift:1`].
  So Darling's SwiftUI has no UIKit hosting.
- **The Darling fork adds 46 public declarations, 26 of them types, over its upstream base** (source diff).
  Among them are `TextField`, `TextFieldStyle`, `PlainTextFieldStyle`, `DragGesture`, `LinearGradient`,
  `RadialGradient`, `BorderedProminentButtonStyle`, `_AllowsHitTestingModifier`, `_ContentShapeModifier`,
  `_MaskEffect`, `_BlendModeEffect`, `_HoverRegionModifier`, `_TaskModifier2` and `_TaskValueModifier2`, plus a
  `Toggle` initialiser. These are the names Darling found applications binding [README.md:29-45].
  [`scripts/srcindex.py`, `data/darling-fork-added-decls.tsv`]

### 2.5 How the OpenSwiftUI symbol set was obtained

- **The Darling fork does not build on Linux.** In an E2B sandbox (image `swift:6.3-noble`, Swift 6.3.3, 8 vCPU / 8 GB),
  `swift build` of darlinghq/OpenSwiftUI@`275d02c1` stopped on Darwin-only code in Darling's commits:
  - `#import <objc/runtime.h>` outside its guard in `OpenSwiftUI_SPI/Overlay/QuartzCore/CALayer+OpenSwiftUIAdditions.m:10`;
  - `public import Symbols` in `ContentTransition.swift:9`;
  - `public import CoreGraphics` in `LinearGradient.swift:1` and `ResolvedGradient.swift:9`;
  - after those were patched, the `CGMutablePath` / `CGPath*` stand-ins in `Shape/Path.swift` (Darling `0019`–`0021`).
  
  The fork is built only by darling-swift's CMake against Darling's SDK [`openswiftui.cmake`], and building that
  means building Darling, which is estimated at 1–2 days [`runtime/ios/PLAN.md:273-277`].
- **So the upstream base commit was built instead.** That is OpenSwiftUI `0f791a97` (2026-09-20), the commit the
  fork sits on. It was built with `OPENSWIFTUI_LIBRARY_EVOLUTION=1`; the package reads its switches with an
  `OPENSWIFTUI_` prefix, and a first build without it lacked resilience-only symbols such as `View`'s method descriptors. The build took 126 s cold plus 59 s
  incremental by swift-build's own report (the sandbox clock was unreliable) and succeeded
  [`scripts/build-openswiftui-linux.sh`].
- **Exported symbols.** These are the GLOBAL symbols with DEFAULT or PROTECTED visibility defined in the objects of
  the targets `OpenSwiftUI` and `OpenSwiftUICore`. There were 63,208 `$s` names. Upstream already compiles
  `OpenSwiftUICore` with `-module-abi-name OpenSwiftUI` [OpenSwiftUI `Package.swift:614`], so all 87,882
  defined `$s` names mangle under the one module `OpenSwiftUI`. That mirrors Apple's SwiftUICore/SwiftUI split, in
  which every import still names `SwiftUI`.
- **Comparison.** Both sides were demangled with `swift-demangle --compact`, the same binary rea calls; a spot check
  through `rea demangle-swift` gave identical output. `OpenSwiftUI` was then rewritten to `SwiftUI` and the strings
  compared [`scripts/compare.py`].
  - "match-modulo-platform-types" means the strings differ only in Linux-vs-Darwin spelling: `Foundation.CGFloat`
    vs `CoreGraphics.CGFloat`, `Foundation.CGPoint` vs `__C.CGPoint`, `Foundation.Bundle` vs `__C.NSBundle`,
    `OpenCoreGraphics.CGLineCap` vs `__C.CGLineCap`, `FoundationEssentials.AttributedString` vs
    `Foundation.AttributedString`. A Darwin target (Darling) spells them the Apple way.
  - "match-modulo-foreign-module-spelling" is looser and unconfirmed. Every foreign module qualifier is stripped and
    `NS` prefixes and `Ref` suffixes are folded. It added only 4 symbols.
  - Matching was also tried against all defined symbols, internal ones included. The result was identical, so
    every match is exported.
- **The fork's delta is accounted for from source.** A missing symbol whose type is one of the 26 types the fork
  adds is reported as "type added by Darling fork". The fork's own build checks that it has no undefined imports,
  but nobody has listed its exports against applications [README.md:87,100: "Not verified: ... an application on
  this build's output"].

## 3. The gap, measured

Full per-symbol table: [`data/gap.tsv`]. Summary output: [`data/gap-summary.txt`].

### 3.1 Coverage

| Set | Symbols | Match | Match modulo platform types | Missing | Weighted coverage |
|---|---:|---:|---:|---:|---:|
| All imports | 3,783 | 1,490 (39.4%) | 119 (3.1%), plus 4 looser | 2,170 (57.4%) | 61.5% |
| Imported by 10 or more apps | 375 | 286 (76.3%) | 13 (3.5%) | 76 (20.3%) | 83.9% |
| Milestone app (§6) | 55 | 50 | 3 | 2 | 98.3% |

Weighted coverage is the share of (symbol × app) bindings that would resolve.

### 3.2 Module rename: done by Darling, and it cannot be a text substitution

- **Every Apple symbol mangles module `SwiftUI`** (`$s7SwiftUI…`). OpenSwiftUI mangles `OpenSwiftUI`
  (`$s11OpenSwiftUI…`). Not one name matches as built upstream.
- **Darling's build fixes this at compile time.** It stages both targets into one module named `SwiftUI`, built
  with `-module-abi-name SwiftUI` and library evolution (§2.4).
- **A text rename does not work.** Replacing `11OpenSwiftUI` with `7SwiftUI` in OpenSwiftUI's mangled names
  reproduces only **1,130 of the 1,490** names that match after demangling. In the other 360, Swift's word
  substitutions renumber. For example, Apple's `$s7SwiftUI4ViewP05_makeC04view…Tq` is OpenSwiftUI's
  `$s11OpenSwiftUI4ViewP05_makeD04view…Tq`: the word index is `C` against `D`, because `OpenSwiftUI` contributes
  one more word. A simple text rename of a built binary is therefore not enough. Compiling under the module name,
  as Darling does, produces the right names by construction.
- **Darling's commit `0002` exists for the same reason.** It respells hand-written `@_silgen_name` manglings for
  module `SwiftUI` [README.md:28]. One example is `$s7SwiftUI3LogO013runtimeIssuesC0So9OS_os_logCvgZ`
  [fork `OpenSwiftUICore/Log/DarlingRuntimeIssuesABI.swift:3`]. 22 apps import that name, and the comparison counts
  it missing because the Linux build compiles the file out.

### 3.3 Why the 2,170 are missing

| Reason | Symbols | Weight | What closes it |
|---|---:|---:|---|
| Type absent from OpenSwiftUI (322 types) | 1,216 | 2,733 | Implementing the type. 306 of these symbols (weight 808) are on types that upstream HEAD `896071ae` now declares, for example `Section`, `Picker`, `Menu`, `LabelStyle`, `ButtonBorderShape`, `Canvas`, `Stepper` and `GroupBox` (source scan) |
| Type present, member or conformance missing | 710 | 1,861 | Adding the overloads, modifiers, environment keys and conformances. The biggest buckets are `View` modifiers (445 symbols, weight 1,151) and `EnvironmentValues` (80 symbols, 34 keys, weight 227) |
| Type present but compiled out on Linux: AppKit | 90 | 469 | Likely present in Darling's macOS build (`NSViewRepresentable`, `NSViewControllerRepresentable`, `NSHostingView`, `NSHostingController`, `NSApplicationDelegateAdaptor`). Needs confirming on a Darling build |
| Type present but compiled out on Linux: UIKit | 84 | 342 | `UIViewRepresentable`, `UIViewControllerRepresentable`, `UIHostingController`, `_UIHostingView`. Darling excludes UIKit [`openswiftui.cmake:301-302`]. These are needed by every Catalyst or iOS app |
| Darwin-guarded | 6 | 8 | `OpenURLOptions` |
| Type added by Darling's fork | 64 | 341 | `DragGesture`, `TextField`, `_TaskModifier2`, `_HoverRegionModifier`, `_ContentShapeModifier`, `BorderedProminentButtonStyle`, gradients, and others. Probably present in Darling's build, which has not been measured |

**Groups with the most missing weight:**

| Group | Missing weight / total weight |
|---|---|
| `View` modifiers | 1,151 / 1,617 |
| `NSViewRepresentable` | 256 / 256 |
| `EnvironmentValues` | 227 / 963 |
| `UIViewRepresentable` | 161 / 161 |
| `ModifiedContent` | 86 / 169 |
| `UIViewControllerRepresentable` | 83 / 83 |
| `Section` | 81 / 81 |
| `Label` | 69 / 69 |
| `NSViewControllerRepresentable` | 69 / 69 |
| `List` | 65 / 65 |
| `Picker` | 61 / 61 |
| `AppStorage` | 61 / 61 |
| `Scene` | 60 / 125 |
| `AccessibilityTraits` | 56 / 56 |
| `DragGesture` | 50 / 50 |

[`data/gap-summary.txt`]

### 3.4 Present is not the same as working

- **Stubs.** The fork's sources call `_openSwiftUIUnimplementedFailure()` or `…Warning()` 307 times.
- **Unfinished files.** 133 of 896 Swift files are marked `Status: WIP`, `Empty` or `Blocked`, and 712 are marked
  `Status: Complete` (grep of the file headers).
- **The AppKit `App.main` path is minimal.** It hosts the first scene's view in a 500×300 `NSHostingController`
  window [fork `OpenSwiftUI/App/App/AppKit/AppKitAppDelegate.swift:57-70`, marked `// FIXME`].

A symbol match therefore proves only that an app links and loads, not that it behaves.

## 4. Name-only gaps vs layout and witness-table gaps

Each symbol is classified by what the dynamic linker and the Swift runtime do with it.
[`data/gap.tsv`, column `layer`]

| Layer | Symbol kinds | Matched | Missing | Fixed by module rename? |
|---|---|---:|---:|---|
| **Name-only** (function) | functions, initialisers, accessors | 694 | 1,005 | Yes, when OpenSwiftUI declares the same API, with the same signature, generic constraints and `@preconcurrency` spelling |
| **Descriptor / witness** | `Ma` metadata accessors, `Mn`, `Mp`, `Mc`, `WP`, `Tq`, `Tl`, `Tn`, `Tb`, opaque type descriptors, enum cases, property descriptors | 871 | 1,147 | Only if the type, the conformance and the protocol requirement list exist. The name is necessary but not sufficient |
| **Layout** | direct type metadata `N` | 48 | 18 | No. The value-witness size and alignment must equal Apple's |

**Name-only gaps (the module rename fixes them once the declaration exists).** The 1,005 missing function
symbols are API surface that the module rename cannot create. They are cheap to add when the type exists: one
declaration each, with the right signature.

Two signature traps showed up:

- **`@preconcurrency`.** Apple's `Button.init(_:action:)` mangles its action as plain `() -> ()`. OpenSwiftUI HEAD
  declares `@preconcurrency … action: @escaping @MainActor () -> Void`
  [upstream `Sources/OpenSwiftUI/View/Control/Button/Button.swift:221-222`]. Without the attribute, the closure would
  mangle `@MainActor` and miss.
- **`@_alwaysEmitIntoClient`.** The app binds the internal target, not the public API. `WindowGroup.init(content:)`
  becomes `WindowGroup.init(id:title:lazyContent:)`, which OpenSwiftUI lacks: it only has the public
  `init(content:)` [base `Sources/OpenSwiftUI/App/Window/WindowGroup.swift:248`].

**Descriptor and witness-table gaps (real types needed).** With library evolution, the client cares less about
witness-table layout:

- An app's own `struct ContentView: View` gets a resilient witness table. The runtime builds it keyed by the
  imported method descriptors (`Tq`), and it fills requirements the app did not implement from the protocol's
  defaults.
- So what matters is that every requirement descriptor the app references exists, and that requirements the app
  relies on defaults for have defaults.
- For `View` itself, all 10 symbols that every conformance imports (`Mp`, `Tl`, `Tn`, the 4 `Tq` and the default
  `_makeView`, `_makeViewList` and `_viewListCount`) **match**. So do those of `App` and `Scene`.
- `ViewModifier` also matches all 10 of its imported symbols (the `Mp`, `Tl`, `Tn`, the 4 `Tq` and the 3 defaults).
  Its `Tq` only appear in a build with library evolution: a first build without it lacked them. That is why the
  library-evolution flag matters as much as the module name.

rea could not check witness tables from the app side:

- `rea inspect-native-dispatch-metadata` on Calculator examined 191 Swift conformance records and decoded 10.
  All 10 are conformances to the app's own protocols.
- The other 181 failed with `Unmapped or ambiguous metadata pointer`. These are the records that point through a
  bind to an imported SwiftUI protocol.
- rea states that it does not decode generic or resilient tables
  (`swift_generic_resilient_witnesses_overrides_async_coroutines: unsupported`).

So witness compatibility rests on the descriptor names above, not on decoded tables.

**Layout gaps (real implementation and verification needed).** Resilient value types are laid out at run time
through metadata, so the app does not hard-code their size. **`@frozen` types are the exception**: inlinable code in
the app reads their fields directly.

- OpenSwiftUI marks at least 198 types `@frozen`. The scan sees the attribute only on the same line or the line
  before. Apps import symbols of 129 of them.
- 624 matched symbols (weight 4,101) sit on 121 frozen types. Among them are `Text`, `Font`, `Color`, `Image`,
  `State`, `Binding`, `ModifiedContent`, `TupleView`, `VStack`, `HStack`, `Alignment`, `EdgeInsets`,
  `_PaddingLayout` and `_FrameLayout`.
- One spot check: OpenSwiftUI's `State` is `@frozen` with `_value: Value` and `_location: AnyLocation<Value>?`
  [fork `OpenSwiftUICore/Data/State/State.swift:257-266`]. Whether that equals Apple's layout was **not verified**,
  because no Apple SDK interface was read.
- These are the gaps that a symbol diff cannot see, and they fail as memory corruption, not as dyld errors.

The import table also says how much SwiftUI internals an app needs:

- 290 imported symbols (weight 1,661) belong to `_`-prefixed types.
- 66 symbols are direct type metadata (`N`).
- Both must exist with Apple's names and, for frozen types, Apple's field order.

## 5. Ranked work list

Effort is engineer-days or weeks for one person familiar with Swift ABI. The estimates are inferred, not
measured. "Weight unlocked" is from [`data/gap.tsv`].

| # | Work item | Unlocks | Kind | Effort |
|---|---|---|---|---|
| 1 | **Build Darling's SwiftUI.framework and gate it on this diff.** Build darling-swift with `DARLING_BUILD_OPENSWIFTUI=ON` (PLAN.md step b.1). Then run `scripts/compare.py` against the real Mach-O exports (`dyld_info -exports` / `llvm-nm`) instead of the Linux proxy. That confirms the 119 platform-type matches, the 90 AppKit-guarded and 64 fork-added symbols, and `Log.runtimeIssuesLog` | precondition for everything; measures the real number | build + tooling | 1–2 d (build) + 0.5 d |
| 2 | **Milestone fixes** (§6): add `Button<Text>.init(_: LocalizedStringKey, action:)` with `@preconcurrency`, and `@usableFromInline init(id: String?, title: Text?, lazyContent: () -> Content)` on `WindowGroup`. Run the counter app on Darling + Xvfb | the 2 missing milestone symbols | name-only | 0.5 d code + 1–3 d bring-up |
| 3 | **Rebase Darling's fork onto upstream HEAD.** Upstream has grown from 3,538 to 4,864 public declarations since the pin (source scan). Several Darling commits become unnecessary [README.md:29] | type-level: at least 306 missing symbols (weight 808) on types now present, plus member gaps such as `Button(LocalizedStringKey)` | merge | 3–5 d |
| 4 | **Common `View` modifiers.** The most-imported missing ones: `listStyle`, `buttonStyle`, `accessibilityElement(children:)`, `toolbar`, `pickerStyle`, `labelStyle`, ... (176 names, 445 symbols, weight 1,151) | custom modifiers, most real apps | descriptor + function | 1–2 wk for the top 50 by weight; months for all |
| 5 | **`EnvironmentValues` keys** (34 keys, 80 symbols, weight 227: `controlSize`, `dynamicTypeSize` and others) | environment reads and writes and their key paths (`MV`) | name-only with storage | 3–5 d |
| 6 | **Frozen-layout verification.** For the 121 frozen types with matched symbols, compare `MemoryLayout` size, stride and alignment and the field offsets between Apple's SwiftUI and the Darling build. Apple's side can be read on any Mac with the CommandLineTools SDK; nothing is downloaded | catches silent corruption in `Text`, `Font`, `Color`, `State`, `Binding`, ... | layout | 3–5 d |
| 7 | **Containers and controls that do not exist** (322 types, 1,216 symbols): `List`, `Section`, `Form`, `ScrollView`, `NavigationStack` and `NavigationSplitView`, `Picker` and styles, `Menu`, `Toolbar*`, `LazyVGrid` and `GridItem`, `Alert`, `AppStorage`, `AccessibilityTraits` | typical productivity apps | full implementation (graph, layout, AppKit backing) | months; much of it tracks upstream |
| 8 | **iOS / Catalyst hosting.** `UIHostingController`, `UIViewRepresentable`, `UIViewControllerRepresentable` and `UIApplicationDelegateAdaptor` exist in OpenSwiftUI only under `os(iOS)`, and Darling excludes UIKit. Implement them over Darling's UIKit, whose `UIView` is an `NSView` [PLAN.md step b.3] | every iOS / Catalyst SwiftUI app (84 symbols, weight 342 in this sample) | implementation | 1–3 wk |
| 9 | **SPI and newest-SDK names** (`*_v1`, `BarMagic*`, `PPTTestCase`, `_TaskModifier2`-style SDK churn) | Apple's own apps, and apps built with the newest SDK | per-name stand-ins, as Darling did for `0018` | ongoing |

**Recommended order:** 1, then 2 (milestone), then 3, then 6, then 4 and 5, then 8 for iOS. Do 6 before
widening the API: a layout mismatch in `Text` or `State` would invalidate every app that "links fine".

## 6. Minimal milestone: "Hello World + Button + @State counter"

**Target app** (what macbox would build with xtool or SwiftPM; it was not compiled here, because there is no SDK):

```swift
import SwiftUI
@main struct CounterApp: App {
  var body: some Scene { WindowGroup { ContentView() } }
}
struct ContentView: View {
  @State private var count = 0
  var body: some View {
    VStack {
      Text("Hello, World!")
      Text("Count: \(count)")
      Button("Increment") { count += 1 }
    }.padding()
  }
}
```

**Expected import set:** 55 symbols, selected from the observed system-app imports by the declarations this source
uses [`data/milestone-symbols.tsv`]. It includes:

- the `App`, `Scene` and `View` protocol descriptors, associated types, conformances and method descriptors;
- `App.main()`;
- the `WindowGroup` descriptor and conformance;
- `State.init(wrappedValue:)` and the getter and setter;
- `Text.init(_: LocalizedStringKey, tableName:bundle:comment:)`;
- the `LocalizedStringKey` literal and interpolation entry points, including
  `appendInterpolation<A: _FormatSpecifiable>(_:specifier:)` and the `Int : _FormatSpecifiable` witness table;
- `SceneBuilder.buildBlock` and the direct type metadata of `Text`;
- `Button`, `VStack`, `TupleView` and `View.padding`.

**Result against the base build:** 50 match, 3 match modulo CGFloat and NSBundle spelling (resolved on a Darwin
target), and **2 missing**:

1. `(extension in SwiftUI):Button< where A == Text>.init(_: LocalizedStringKey, action: () -> ()) -> Button<Text>`.
   It is present in upstream HEAD with `@preconcurrency`. Cherry-pick or rebase.
2. `WindowGroup.init(id: String?, title: Text?, lazyContent: () -> A)`. This is the `@_alwaysEmitIntoClient`
   lowering of `WindowGroup { }`. Add it as an internal `@usableFromInline` initialiser that forwards to the
   existing one.

**Runtime path once linked (from the fork's source, not run):**

1. `App.main()` → `runApp` → `NSApplicationMain` with an `AppDelegate`.
2. The delegate hosts the first scene's view in an `NSHostingController` window
   [`AppKitAppDelegate.swift:57-70`].
3. `@State` invalidation works through Darling's OpenAttributeGraph fixes `0003`–`0007` [README.md:33-36].
4. A tap on a `Button`'s label runs its action (Darling stand-in `0013`) [README.md:35].

**Effort:** 2–4 days after item 1, with the risk in Darling bring-up, not in the ABI. Pass criteria:

- the app launches with no `dyld: Symbol not found` (run with `DARLING_DYLD_COLLECT_MISSING` to list any stragglers
  [README.md:88]);
- an Xvfb screenshot shows both texts;
- an `xdotool` click on the button changes "Count: 0" to "Count: 1".

This exercises a macOS-built app. An iOS-built (xtool) counter app also needs work item 8, because it binds the
UIKit app lifecycle.

## 7. Limitations

- **The supply side is a Linux proxy.** Darling's actual `SwiftUI.framework` was not built (§2.5). Expect it to
  match somewhat more:
  - the 119 platform-type matches;
  - the AppKit-guarded types (90 symbols);
  - the fork's additions (64 symbols);
  - names that Darwin-only code paths define.
  
  It could also match slightly less, if staging or Darling's SDK changes signatures. Work item 1 replaces the proxy
  with the real binary.
- **The demand side is Apple's first-party macOS apps** (SDK 26.7, with SPI), not third-party or iOS apps. It
  overstates new and SPI API and understates iOS-only API: 11 Catalyst apps are the only iOS-shaped signal.
- **The milestone import set is inferred,** from declarations matched in observed imports, not from a compiled
  binary.
- **Matching is by demangled string.** Two different manglings that demangle identically would be counted as a
  match. That is not expected for Swift.
- **Layout and behaviour were not tested** (§3.4, §4).
- **rea coverage.** rea was used to:
  - demangle all 3,783 imports and spot-check the OpenSwiftUI side (`demangle-swift`);
  - read Calculator's build metadata (`inspect-macho`);
  - try to decode conformances and witness tables (`inspect-native-dispatch-metadata`). That gave 10 of 191; the
    rest are resilient or external.
  
  rea was **not** run on the OpenSwiftUI side beyond the demangle spot check. The 93,530 OpenSwiftUI names were
  demangled with `swift-demangle --compact` directly, the binary rea wraps, because one `npx` call per 250 names was
  too slow. `inspect-native-dispatch-metadata` and `inspect-binary-layout` were not run on OpenSwiftUI either: the
  ELF objects were not kept after the sandbox was destroyed, and rea reports resilient and generic witness tables as
  unsupported. A Darling Mach-O build (work item 1) is the right target for them.
- **Sources:** darling-swift @`376a7f98`, darlinghq/OpenSwiftUI @`275d02c1`, OpenSwiftUIProject/OpenSwiftUI
  @`0f791a97` (built) and @`896071ae` (source scan only). Imports were read from `/System/Applications` on macOS
  26.7.1 (25G241).
