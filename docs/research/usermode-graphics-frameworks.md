# User-mode iOS on Linux: graphics, frameworks, runtime services, legal

Scope: what macbox would need, beyond syscalls, to run an **unmodified, developer-built iOS app**
(unencrypted, built by the user with xtool) as a native user-mode process in an ARM64 or x86_64
Linux sandbox without full iPhone emulation. Baseline sandbox (coordinator constraint): **4 GB RAM,
no GPU**, with headroom left for the agent and build tools.

The XNU/Mach syscall, Mach-O loader and dyld side is covered elsewhere. This note assumes a working
Mach-O loader plus libSystem and Mach-port emulation, of the kind Darling provides.

Citation conventions:
- `vphone-linux/...` = `/private/tmp/claude-501/s/289008262194/scratchpad/src/YahiaAngelo_vphone-linux/...`
- `darling/...` = `.../scratchpad/src/darling/...` (checkout `19573d15`, 2026-12-10)
- `touchHLE/...` = `.../scratchpad/src/touchHLE/...`
- Items marked **[unverified]** come from background knowledge and were not fetched in this session.
- Items marked **[estimate]** are arithmetic or engineering estimates, not measurements.

## TL;DR

1. **Two routes, and the license decides between them.**
   - **Route A** loads Apple's own iOS framework binaries (UIKit, SwiftUI, QuartzCore and the rest,
     from a simulator runtime or a `dyld_shared_cache`) and replaces only the bottom layer: Metal,
     IOSurface, and the daemons.
   - **Route B** is clean-room: open reimplementations of the frameworks, in the style of
     touchHLE, Wine and Darling.
   - The Xcode and Apple SDKs Agreement says, in so many words, that you may not "attempt to run any
     part of the Apple Software on non-Apple-branded hardware" (§2.5). §2.7 says you may not
     "install, use or run the Apple Software ... on any non-Apple-branded computer". Both block
     Route A as a product. Route A also does not fit in 4 GB with the daemons it drags in.
   - **Route B is the only shippable route.**
2. **Graphics is not the hardest part.** For a user-built UIKit or SwiftUI app, the first screen
   needs no Metal at all:
   - Compose the CALayer tree on the CPU at 1x or 2x scale.
   - Add metal2vulkan's Metal-on-Vulkan runtime, on lavapipe, only for apps that use Metal directly.
   - metal2vulkan turns out to be a real Metal-API-on-Vulkan library with an AIR to SPIR-V compiler
     (LGPL-3.0-or-later option). It is not only a paravirtual-GPU translator.
3. **The hardest part is SwiftUI binary compatibility.**
   - OpenSwiftUI claims **source** compatibility only.
   - A binary built against Apple's `SwiftUI.swiftinterface` imports `$s7SwiftUI...` symbols.
     Matching them means rebuilding a reimplementation under the module name `SwiftUI`, with library
     evolution, and covering every symbol the app imports.
   - Effort is months for one demo app and years for general apps.
   - UIKit is easier because Objective-C binds by class and selector name. Darling already has a
     22-file clean-room UIKit seed.
4. **Darling is now the natural base for Route B.** It is GPL-3.0, its UIKit is clean-room with
   documented provenance rules, and its tree vendors the pieces Route B needs:
   - OpenSwiftUI, OpenAttributeGraph, OpenRenderBox and OpenCoreGraphics;
   - swift-foundation;
   - a `darling-metal` unit.
5. **x86_64 sandboxes do not need CPU emulation.**
   - xtool registers `x86_64-apple-ios-simulator` and `arm64-apple-ios-simulator` triples
     (`docs/research/xtool.md:27,74`).
   - Build the simulator slice that matches the host arch. The binary stays unmodified, just
     targeted at the simulator platform.
6. **Memory.**
   - A Route B runtime with a CPU compositor at 1x or 2x is about 150–300 MB **[estimate]**.
   - Adding lavapipe costs about +100–250 MB **[estimate]**.
   - Default to **2x (780x1688)** for screenshots. Use **1x (390x844)** when memory is tight.
   - Never run 3x by default on a no-GPU 4 GB box.

---

## 1. Graphics

### 1.1 What iOS rendering actually is

- **The pipeline.**
  - UIKit and SwiftUI build a CALayer tree in the app process.
  - CoreAnimation commits transactions to the **render server**, which on iOS lives out of process
    in `backboardd`.
  - The render server composes the layers with Metal into IOSurfaces and scans out to the display.
  - **[unverified, well known]** vphone-linux's own profile confirms that the work is split across
    processes. While scrolling Settings, vCPU time goes about 35% to the Settings app, 23% to
    backboardd, 6% to SpringBoard and 4% to MTLCompilerService (`vphone-linux/docs/PERFORMANCE.md:138-141`).
- **App-supplied shaders.** Only apps that use Metal directly (MetalKit, SpriteKit, SceneKit,
  custom `.metal` files) ship their own shaders. A plain UIKit or SwiftUI app has none; all its
  shaders are inside Apple's frameworks (QuartzCore, RenderBox).
- **OpenGL ES** is deprecated since iOS 12 but still present **[unverified]**. touchHLE implements
  GLES 1.1 for old games (`touchHLE/README.md:49`).

### 1.2 vphone-linux's GPU stack: what reims-vgpu and metal2vulkan really are

The brief assumed these "translate Apple's paravirtual GPU commands, not the Metal API". That is
only half right.

- **reims-vgpu, vphone fork.** It implements the **host side of Apple's ParavirtualizedGraphics
  (PVG) protocol**: the command FIFO, resources, IOSurfaces, displays and per-task GPU processes.
  - The guest runs Apple's own PVG Metal driver, `AppleParavirtGPUMetalIOGPUFamily.bundle`, taken
    from a cloudOS IPSW.
  - Sources: `vphone-linux/docs/ARCHITECTURE.md:138-140`; `docs/research/vphone-linux.md`, "Apple
    artifacts".
  - It is statically linked into QEMU through the `apple-gfx-mmio` device: GPU at `0x30200000`,
    IOSurface mapper at `0x30210000` (`ARCHITECTURE.md:123-136`).
- **reims-vgpu, upstream (steelbrain).** This is a *different* design: "a virtual GPU for macOS
  VMs" with its own PCI device `1234:5247`.
  - Its own guest kexts and "Metal bundle turns macOS's Metal calls into the device's command
    stream".
  - Licence GPL-2.0-or-later OR LGPL-3.0-or-later; "experimental" / "largely stabilized".
  - Source: https://github.com/steelbrain/reims-vgpu
- **metal2vulkan.** This is the reusable piece. Upstream README: it "runs Metal shaders and Metal
  programs on Vulkan".
  - It reads AIR (metallib or AIR bitcode) and emits SPIR-V per stage, a pipeline layout and
    fixed-function state.
  - It covers compute, render, tessellation, tile and mesh pipelines.
  - `metal2vulkan-runtime` is "the Metal API on Vulkan": devices, buffers, textures, samplers,
    queues, command buffers, encoders and pipeline states, via `ash`.
  - It refuses inputs it cannot run exactly.
  - Beta 0.2.0, not on crates.io, needs Vulkan 1.3 and Rust ≥ 1.98.
  - Licence GPL-2.0-or-later OR LGPL-3.0-or-later.
  - Source: https://github.com/steelbrain/metal2vulkan
  - The vphone fork adds what iOS needs: runtime-compiled metallibs with no extended header,
    4-byte bind offsets, `RGB8_444_2P` YCbCr render targets over iOS's private `'_RB4'`
    IOSurfaces, framebuffer fetch, and a bigger pipeline cache (`ARCHITECTURE.md:153-163`).
  - It also runs on Asahi's Honeykrisp, which needs dma-buf import in place of
    `VK_EXT_external_memory_host` and framebuffer fetch without pixel interlock
    (`vphone-linux/docs/KVM.md:222-235`).
  - It runs on **lavapipe** when the Vulkan driver lacks host-pointer import
    (`vphone-linux/docs/TROUBLESHOOTING.md:140-144`).
- **What this means for user mode.**
  - metal2vulkan already proves that iOS's real compositor and widget shaders (AIR) translate to
    SPIR-V and run on Vulkan, including lavapipe.
  - For user mode it can back a `Metal.framework` replacement.
  - The gap is the binding layer: the runtime is a **Rust API, not an Objective-C
    `Metal.framework`**. A user-mode app calls `MTLCreateSystemDefaultDevice()` and sends
    Objective-C messages to `id<MTLDevice>` objects. A shim is needed:
    - a Mach-O `Metal.framework` exporting the C entry points, with Objective-C classes
      implementing the `MTL*` protocols;
    - each class forwarding to a C ABI over `metal2vulkan-runtime`;
    - `newLibraryWithSource:` (MSL **source**) is **not** covered, because metal2vulkan consumes
      AIR. On a device, MSL source is compiled by MTLCompilerService using Apple's closed compiler.
      Apps built by the user ship `default.metallib` (AIR) compiled at build time, but **xtool on
      Linux has no `metal` compiler** **[unverified: check xtool's SDK build]**, so Metal-using
      apps built on Linux may have no metallib at all.
  - Effort for that shim: **months**, for a useful subset.
  - Upstream `docs/METAL-COVERAGE.md` 404'd on `main`, so coverage was not checked (see Unknowns).

### 1.3 Other Metal and Vulkan translators

| Project | Direction | License | Relevance |
|---|---|---|---|
| metal2vulkan (above) | Metal API + AIR → Vulkan/SPIR-V | GPL-2.0+ OR LGPL-3.0+ | **Direct fit.** The only open Metal-on-Vulkan with an AIR front end found |
| MoltenVK **[unverified]** (https://github.com/KhronosGroup/MoltenVK) | Vulkan → Metal, using SPIRV-Cross SPIR-V → MSL | Apache-2.0 | Wrong direction. Useful only as a mapping reference (MSL ↔ SPIR-V feature table in SPIRV-Cross) |
| KosmicKrisp (LunarG, Mesa) | Vulkan → Metal 4 on macOS | MIT (Mesa) | Wrong direction. Vulkan 1.3 conformant October 2025 and 1.4 September 2026; replacing MoltenVK; needs macOS 26 ([Khronos](https://khronos.org/blog/from-portability-to-conformance-a-new-chapter-for-layered-vulkan-on-apple), [Phoronix](https://www.phoronix.com/news/KosmicKrisp-Vulkan-1.4-2026), [Mesa docs](https://docs.mesa3d.org/drivers/kosmickrisp.html)) |
| Mesa `asahi` + Honeykrisp | Vulkan/GL → Apple AGX hardware ISA (reverse-engineered) | MIT | Vulkan 1.4 conformant December 2024; GL 4.6, GLES 3.2 and OpenCL 3.0 conformant ([Rosenzweig](https://rosenzweig.io/blog/vulkan-14-sur-asahi-linux.html), [Asahi](https://asahilinux.org/2024/06/vk13-on-the-m1-in-1-month/)). See below |

**Could the Asahi work help translate Metal or AIR?** Not directly.

- Its compiler goes NIR → AGX machine code. The direction is *to* Apple GPU hardware, not *from*
  Metal.
- It does not parse AIR or Metal command streams **[unverified detail]**.
- It matters only if the sandbox host is an Apple Silicon Mac running Asahi Linux. Then Honeykrisp
  is the Vulkan driver under metal2vulkan, as vphone-linux's KVM path does (`KVM.md:136-141,222-235`).
- Cloud ARM64 sandboxes (Graviton, Ampere) have no AGX, so it is irrelevant there.
- **AIR → SPIR-V feasibility** is not theoretical: metal2vulkan does it in production for iOS 26
  SpringBoard. AIR is LLVM bitcode with `air.*` intrinsics and metadata; metal2vulkan has its own
  bitcode reader (`metal2vulkan-air`).

### 1.4 Software rendering at iPhone resolutions (no GPU, 4 GB)

Exact surface sizes (BGRA8, 4 bytes per pixel):

| Scale | Pixels (iPhone 12–15-class, 390x844 pt) | One full-screen surface | 3 swapchain buffers |
|---|---|---|---|
| 3x | 1170x2532 = 2,962,440 | 11.9 MB | 35.6 MB |
| 2x | 780x1688 = 1,316,640 | 5.3 MB | 15.8 MB |
| 1x | 390x844 = 329,160 | 1.3 MB | 4.0 MB |

Precedent: vphone-linux already defaults its guest to 1x (430x932), with 1/9 of the 3x pixels
(`vphone-linux/docs/ADVANCED.md:75-81`, `PERFORMANCE.md:147,190`).

**Estimates** (stated assumptions, no measurement):

- **Layer backing stores.** A simple app has 3–8 full-screen-equivalents of layer contents:
  window, navigation bar, text layers, button layers, plus CA's intermediate surfaces.
  - At 3x: 36–95 MB.
  - At 2x: 16–42 MB.
  - At 1x: 4–11 MB.
- **Composition cost.** A frame with about 4x overdraw touches about 11.8 Mpx at 3x, 5.3 Mpx at 2x
  and 1.3 Mpx at 1x.
  - Assumption: one modern core blends roughly 0.5–1 Gpx/s with SIMD.
  - 60 fps at 3x is about 1–1.5 cores of pure blending.
  - At 2x it is under half a core; at 1x it is negligible.
  - An agent harness needs **on-demand** frames (on commit or screenshot), not 60 fps, so idle CPU
    can be about 0.
- **lavapipe.** No modern lavapipe benchmark at these sizes was found. The best public figure is
  old LLVMpipe GL: about 26 fps at 1080p for Quake-era games on a 6-core Sandy Bridge-E
  ([Phoronix](https://www.phoronix.com/review/intel_i73960x_llvmpipe/3)). CoreAnimation-style 2D
  composition (textured quads, blends, a few blurs) is far lighter than games.
  - RSS **[estimate]**: about 100–250 MB per process (LLVM JIT, Mesa, per-pipeline JIT code, a
    thread pool of nCPU), plus file-backed `libLLVM` that is shared.
  - Each new pipeline costs JIT time. vphone saw 12–113 ms per shader compile on a real GPU stack
    (`PERFORMANCE.md:130-131`), and lavapipe adds LLVM codegen on top.
  - Gaussian blur materials (UIVisualEffectView, SwiftUI `.material`) are the expensive case on CPU.
- **Recommendation.**
  - **Default 2x** (780x1688). It matches the 2x Retina class, keeps text legible for
    vision-model screenshots, and costs about 5 MB per surface.
  - Expose `scale=1` for tight boxes and `scale=3` only on GPU hosts.
  - Screenshots for LLM agents get downscaled anyway, typically to ≤1568 px on the long edge
    **[unverified]**.

### 1.5 Recommended graphics architecture (Route B)

The minimal path needs no Metal at all:

1. **In-process CoreAnimation.** A clean-room `QuartzCore.framework` keeps the CALayer tree and
   implicit transactions in the app process. On commit, it rasterizes on the CPU with a 2D library:
   - layer `contents` (CGImage / backing store);
   - `backgroundColor`, `cornerRadius`, `borderWidth`, `opacity`;
   - 2D affine `transform`, `masksToBounds`, `shadow*` (later).
2. **No out-of-process render server at first.** Write the final frame into a shared-memory
   "IOSurface" (memfd) that the macbox host reads for screenshots and streaming. A separate
   render-server process can come later, if multi-process scenes are ever needed.
3. **Drawing libraries.**
   - CoreGraphics: OpenCoreGraphics (vendored in Darling) or a Skia/tiny-skia/cairo backend.
   - CoreText: FreeType + HarfBuzz.
4. **Phase 2: Metal.** A `Metal.framework` Objective-C shim over `metal2vulkan-runtime`, on lavapipe
   in no-GPU sandboxes. A `CAMetalLayer` drawable is a VkImage read back into the compositor.
   Needed only for apps using MetalKit, SpriteKit or SceneKit, or for GPU-composited CA if CPU
   composition becomes the bottleneck.

Effort bands:

| Piece | Band |
|---|---|
| CPU CA compositor for the basic layer properties | **weeks** (4–8) |
| CoreText + CoreGraphics subset for labels and buttons | **weeks–months** |
| Metal shim over metal2vulkan | **months** (3–6 for a useful subset; MSL-source compile is out of scope) |

---

## 2. Runtime: frameworks, daemons, services

### 2.1 What a launching UIKit or SwiftUI app touches (device iOS) **[unverified, well known]**

| Piece | Role | Route A (Apple binaries) | Route B (clean-room) |
|---|---|---|---|
| launchd + XPC (`libxpc`, bootstrap) | Service lookup for every daemon below | Required. Darling has libxpc and launchd (`darling/src/launchd`, `src/external/libxpc`) | Minimal: in-process stubs; lookups for unknown services fail softly |
| **backboardd** | HID event routing (touches → app), display, **CoreAnimation render server** | Required (or a replacement that speaks CA's private render-server protocol: closed, undocumented) | Not needed. In-process compositor; touches injected straight into the app's event queue |
| **SpringBoard / FrontBoard** | App lifecycle; since iOS 13 `UIApplicationMain` asks FrontBoard for an `FBSScene` | Required: UIKit blocks without a scene host. Private FrontBoardServices protocol | Not needed. Clean-room `UIApplication` creates its own `UIWindowScene` (Darling's has `UIWindowScene.m`) |
| runningboardd / assertiond | Process assertions, jetsam | Needed (Apple UIKit talks to it) | Stub |
| **IOSurface** | Cross-process shareable pixel buffers (IOKit user client) | Required; must emulate the IOSurface kernel object | Small user-mode implementation on memfd. Darling has `src/frameworks/IOSurface` |
| cfprefsd | `NSUserDefaults`/`CFPreferences` backing store | Needed (Darling has `src/cfprefsd`) | In-process plist read/write is enough |
| MobileGestalt (`libMobileGestalt`) | Device model, screen scale, capabilities | Needed; UIKit queries it at launch | Static table. Darling has `src/libMobileGestalt` |
| fontservicesd / `fontd` | System font registry | Needed for Apple CoreText | Bundle fonts (e.g. Inter / SF-metric-compatible open fonts) directly |
| securityd / keychain | Keychain, code signing checks | Only if the app uses keychain | Stub; file-backed keychain later |
| lsd / containermanagerd / installd | Bundle registry, sandbox container paths | Needed | `NSHomeDirectory()` and container paths set by the loader |
| MTLCompilerService | Compiles MSL / specializes pipelines | Needed if Metal | Replaced by metal2vulkan in-process |
| CoreFoundation | Base types | APSL open source (CF-Lite; `darling/src/external/corefoundation`) | Same |
| libobjc | Objective-C runtime (Apple ABI) | Apple `objc4`, APSL, open (`darling/src/external/objc4`) | Same. GNUstep libobjc2 is **not** Apple-ABI-compatible **[unverified detail]** |
| Swift runtime (`libswiftCore`) | Swift stdlib | Apache-2.0, open; build for the Darwin ABI (`darling/src/external/swift`) | Same |
| **Foundation** | NSString, NSRunLoop, NSURL... with Objective-C classes | Apple's (closed) | swift-corelibs-foundation does **not** fit: it "builds for non-Darwin platforms only", targets "platforms where there is no Objective-C runtime", and its `NSObject` is a Swift reimplementation ([repo](https://github.com/swiftlang/swift-corelibs-foundation)). Use Darling's Objective-C Foundation (`src/external/foundation`, darling-foundation) for ObjC classes, plus swift-foundation (`src/external/swift-foundation`, `release/6.3`) for the Swift overlay types (`URL`, `Data`, `JSONDecoder`) |
| **UIKit** | Closed | Apple's | Clean-room. Darling's UIKit: 22 `.m` files, about 2.1k lines, installed under `/System/iOSSupport`, hosted on Darling's AppKit (`UIWindow.m:31` creates an `NSWindow`); tests include `uikit_hello_window.m` (delegate, window, VC, label; "needs a display") (`darling/src/frameworks/UIKit/README.md:1-30`) |
| **SwiftUI** | Closed; built on AttributeGraph, RenderBox, CoreAnimation | Apple's | OpenSwiftUI (MIT): "A SwiftUI source compatibility framework", "early development"; Linux has build, test and stdout-renderer deployment only, and "Linux UI framework integration is not available yet" ([repo](https://github.com/OpenSwiftUIProject/OpenSwiftUI)). OpenAttributeGraph is WIP (0.5.0). Darling vendors both plus OpenRenderBox, OpenObservation and OpenCombine (`darling/.gitmodules:501-520`) |
| Combine / Observation | Used by SwiftUI apps | Apple's | OpenCombine, OpenObservation (vendored by Darling) |

### 2.2 The SwiftUI binary-compatibility problem (the critical risk)

- **What the app imports.** An xtool-built SwiftUI app is compiled against Apple's
  `SwiftUI.swiftinterface` from the darwin SDK. It links to `/System/Library/Frameworks/SwiftUI.framework`
  and imports symbols like `$s7SwiftUI4TextV...`, protocol descriptors, witness tables and metadata
  accessors.
- **Why OpenSwiftUI does not load as-is.** It is module `OpenSwiftUI`, so its symbols are
  `$s11OpenSwiftUI...` and do not resolve. Its README claims only source compatibility.
- **The inferred route.** SwiftUI is built with library evolution, so client code reaches types only
  through exported accessors and resilient witness tables, not through layouts. A reimplementation
  compiled with `-module-name SwiftUI -enable-library-evolution`, declaring the *same public
  signatures*, would therefore produce matching mangled names for the declarations it implements.
  The missing ones can be bound lazily to trapping stubs that log the symbol name.
- **Risks.**
  - Every inlinable (`@inlinable`/`@_alwaysEmitIntoClient`) body in Apple's interface is already
    compiled into the app. It can call internal-but-`@usableFromInline` SwiftUI symbols that must
    also exist.
  - Generic signatures, availability-renamed symbols and opaque result type descriptors
    (`some View`) must match exactly.
  - Reading Apple's `.swiftinterface` to reproduce declarations is "public header" use. Darling's
    rules count it as acceptable evidence (`darling/AGENTS.md:28-31`).
- **Effort.**
  - A counter-with-a-button demo (`WindowGroup`, `VStack`, `Text`, `Button`, `@State`): **3–6 months**
    on top of a working UIKit-free host.
  - General apps (`List`, `NavigationStack`, `.sheet`, animations, `@Observable`): **years**, which
    matches OpenSwiftUI's own progress.
- **Pragmatic fallback.** Since the user owns the source, a "compat build" mode can rebuild the app
  with `import OpenSwiftUI` aliased to `SwiftUI`.
  - This violates "unmodified binary", but it is weeks of work rather than months.
  - It is worth offering as an explicitly lower-fidelity tier.

UIKit is easier. Objective-C binds by **class name and selector at run time**, so any `UIView`,
`UILabel` or `UIButton` class with the right selectors satisfies the binary. Only C functions
(`UIApplicationMain`, `UIGraphicsGetCurrentContext`, `UIRectFill`) and global constants
(`UIApplicationLaunchOptionsKey`, notification names) need exact symbol names. Swift UIKit apps
also use the Swift overlay: `libswiftUIKit` is small, and some of its code is inlined.

### 2.3 Other open alternatives

- **touchHLE** (MPL-2.0 source; binaries GPLv3+). HLE: "takes the place of iOS and provides its own
  implementations of the system frameworks (Foundation, UIKit, OpenGL ES, OpenAL, etc)". dynarmic
  runs only the app and a few dylibs (`touchHLE/README.md:5,123`).
  - Targets iPhone OS 2–iOS 4, 32-bit. 64-bit iOS: "Never" (`README.md:11`).
  - "UIKit is easily the most hacky and incomplete" (`README.md:49`).
  - Value: the architecture pattern (Rust host, Mach-O loader, NIB archive reader, GLES on host GL)
    and the legal stance, not code reuse.
- **Darling** (GPL-3.0, `darling/LICENSE`).
  - Clean-room by policy: "API compatibility with the publicly documented contracts". No
    disassembly or decompilation of Apple binaries, no leaked material, provenance note per PR
    (`darling/AGENTS.md:18-21,121-125,268-280`).
  - GUI status: Cocoa "Hello World" level, "highly experimental"; AI-assisted development is
    ongoing ([Neowin](https://neowin.net/news/this-project-is-now-using-ai-to-build-a-wine-like-layer-for-running-macos-apps-on-linux), [Linuxiac](https://linuxiac.com/darling-turns-to-ai-to-accelerate-macos-compatibility-on-linux/)).
  - The checkout is moving fast: UIKit, OpenSwiftUI, `darling-metal` (`darling/src/CMakeLists.txt:768-772`,
    `.gitmodules:448-450`) and cocotron-derived AppKit.
  - GPL-3.0 means macbox should run it as a **separate process**, as it already does for QEMU
    (`docs/ARCHITECTURE.md`, "External tools always run as separate processes").
- **GNUstep** **[unverified]**. LGPL Foundation/AppKit with a different Objective-C ABI (libobjc2,
  non-fragile but not Apple's). Not binary-compatible with Apple Mach-O apps; useful only as reference.
- **WinObjC** (Microsoft, MIT, archived) **[unverified]**. Source-level UIKit on Windows: proof that
  a UIKit subset is tractable at source level, not at binary level.
- **Cycada / Cider** (Columbia, ASPLOS 2014). Ran unmodified iOS apps on Android using **Apple's own
  iOS libraries** plus "diplomatic functions" bridging GL to Android drivers
  ([paper](https://www.cs.columbia.edu/~alduaij/pubs/cider-asplos2014.pdf),
  [project](https://systems.cs.columbia.edu/projects/cycada)). A research precedent for Route A,
  never productized.

### 2.4 Minimal viable slices (Route B)

Target: a user-built app renders its first screen and reacts to a tap, with screenshot plus tap
exposed to macbox.

**Slice U: UIKit-only app** (`UIApplicationMain`, `UIWindow`, `UIViewController`, `UILabel`,
`UIButton` with target/action):

1. Loader + libSystem/Mach + objc4 + CF + Darling Foundation + Swift runtime. Assumed from the
   syscall work.
2. `UIKit`:
   - `UIApplicationMain`: delegate, `didFinishLaunching`, main run loop.
   - `UIScreen` with the configurable scale.
   - `UIWindow`/`UIView` hierarchy with frames, hitTest and `touchesBegan/Ended`.
   - `UIControl` target/action, `UILabel`, `UIButton(.system)`, `UIColor`, `UIFont`.
   - Darling has seeds for nearly all of these, but its UIWindow hosts on AppKit/X11. macbox needs
     a headless host that composites to memfd instead.
3. `QuartzCore`: CALayer tree + CPU compositor (§1.5).
4. `CoreGraphics`/`CoreText`: fill rect, draw text line.
5. Input: macbox `tap(x,y)` → a `UITouch` began/ended pair delivered through `UIApplication
   sendEvent:`. Screenshot = read the memfd surface.
6. Stubs: MobileGestalt table, in-process `NSUserDefaults`, no daemons.

Effort: **2–4 months** after the loader works.

**Slice S: SwiftUI counter app.** Slice U plus:

- the SwiftUI ABI shim (§2.2) built from OpenSwiftUI + OpenAttributeGraph;
- `UIHostingController`-equivalent glue to the CA tree;
- OpenObservation/OpenCombine for `@State` invalidation;
- `App`/`Scene`/`WindowGroup` lifecycle.

Effort: **+3–6 months**, with high risk. Track the unresolved-symbol count per test app as the
progress metric.

**Explicitly out of the minimal slice:** Metal, AVFoundation, WebKit, keychain, push, StoreKit,
storyboards/NIBs (xtool-built SwiftPM apps generally have none), multi-scene, keyboard/IME, and
accessibility tree. Accessibility is important for agents later; Route B can expose its own view
tree directly, which is easier than on a real device.

---

## 3. Legal

### 3.1 Apple's licences

- **Xcode and Apple SDKs Agreement** (https://www.apple.com/legal/sla/docs/xcode.pdf, text extracted
  in this session):
  - §2.2.A: the licence is to "install a reasonable number of copies of the Apple Software on
    Apple-branded computers". Non-macOS SDKs are "solely to test and develop Applications that are
    specifically for use with the applicable Apple-branded products".
  - §2.5: "You are expressly prohibited from separately using the Apple SDKs or attempting to run
    any part of the Apple Software on non-Apple-branded hardware."
  - §2.7: "You agree not to, install, use or run the Apple Software or Apple Services on any
    non-Apple-branded computer or device, or to enable others to do so". The same section forbids
    hosting "on any website or server", redistribution, and "decompile, reverse engineer,
    disassemble ... decrypt, modify".
  - The simulator runtimes are part of this "Apple Software". So Route A (running the iOS simulator
    runtime or any Apple framework binary on Linux) breaches the agreement for the user, and macbox
    would be "enabling others to do so".
  - **Note:** xtool itself unpacks Xcode.xip on Linux to build its SDK. The current macbox build
    path is already in tension with §2.5/§2.7. That is a pre-existing product risk and should be
    flagged separately.
- **iOS/iPadOS SLA** (iOS 18 PDF, extracted):
  - §2(a): "a limited non-exclusive license to use the Apple Software on a single Apple-branded
    Device".
  - §2(d): no "copy ... decompile, reverse engineer, disassemble, attempt to derive the source code
    of, decrypt, modify, or create derivative works".
  - Running Apple frameworks from an IPSW's `dyld_shared_cache` off-device breaches §2(a).
- **`dyld_shared_cache` redistribution.** Barred by both agreements (no redistribution, no hosting
  on a server). Even a "bring your own IPSW" model only shifts the breach to the user.
  - vphone-linux's stance: download from Apple's CDN at run time and ship no Apple content
    (`docs/research/vphone-linux.md`, Licensing).
  - That is a distribution hygiene measure, not a licence.

### 3.2 Corellium v. Apple

- **Dec 29, 2020 (S.D. Fla. 9:19-cv-81160).** Summary judgment for Corellium on copyright: its iOS
  virtualization was **fair use**, heavily tied to its security-research purpose and its
  transformative features. The DMCA §1201 claims survived summary judgment
  ([ruling](https://kittens.eff.org/files/2021/02/03/corellium_sj_ruling.pdf),
  [Copyright Office summary](https://www.copyright.gov/fair-use/summaries/appleinc-corellium-sdfla2020.pdf)).
- **Aug 2021.** Apple **dismissed the DMCA claim with prejudice** under a confidential term sheet.
  So there is **no ruling** on whether Corellium's handling of iOS images circumvented protection
  measures ([stipulation, docket 1010](https://storage.courtlistener.com/recap/gov.uscourts.flsd.555634/gov.uscourts.flsd.555634.1010.0.pdf),
  [The Register](https://www.theregister.com/2021/08/11/apple_corellium_lawsuit/)).
- **May 8, 2023 (11th Cir. No. 21-12835).** Fair use **affirmed**, in an **unpublished**
  (non-precedential) opinion. Other claims were remanded, including contributory infringement and
  icons/wallpapers. Rehearing en banc was denied
  ([opinion](https://media.ca11.uscourts.gov/opinions/unpub/files/202112835.pdf),
  [summary](https://www.copyright.gov/fair-use/summaries/Apple-Inc-v-Corellium-LLC-21-12835-11th-Cir-2023.pdf),
  [EFF](https://www.eff.org/deeplinks/2023/05/federal-appeals-court-gets-it-fair-use-protects-security-research-tools)).
- **Dec 2023.** Confidential settlement of everything remaining
  ([The Register](https://theregister.com/software/2023/12/18/apple-corellium-settle-ios-virtualization-case/1152994),
  [MacRumors](https://www.macrumors.com/2023/12/15/apple-and-corellium-reach-settlement/)).
- **Implications for macbox.**
  1. The win was fact-specific (security research) and is unpublished. It is not a safe harbour for
     a general app-testing product running iOS.
  2. It addressed copyright, not the contract. The SLA/SDK claims above were not what was decided.
  3. It took Corellium four years of litigation.
  4. Clean-room Route B does not copy iOS at all, so the Corellium question mostly does not arise
     for it.

### 3.3 Clean-room projects' positions

- **Wine** **[unverified, well known]**: clean-room reimplementation of Win32 with no Microsoft
  code, LGPL, more than 30 years without a successful legal challenge.
- **Darling**: written clean-room rules. Public docs and headers, black-box behavioural tests and
  human-supplied backtraces are allowed. Disassembly or decompilation of Apple binaries and leaked
  material are forbidden. Every PR carries a provenance note (`darling/AGENTS.md:95-125,268-280`).
- **touchHLE**: ships no Apple code. Disclaims affiliation; "Only use touchHLE to emulate software
  you have obtained legally" (`touchHLE/README.md:21-23`).
- **What macbox Route B should adopt.**
  - Darling's rules verbatim for any framework code.
  - Fonts and system images replaced by open assets: Apple's SF fonts and SF Symbols are
    Apple-licensed and not redistributable **[unverified for SF Symbols]**. See SDK §2.10 on
    System-Provided Images.
  - Trademark care in naming: "Metal is a trademark of Apple" disclaimers, as metal2vulkan does.

### 3.4 DMCA §1201 and FairPlay

- **App Store binaries are FairPlay-encrypted.** `LC_ENCRYPTION_INFO_64` has `cryptid=1`.
  Decrypting them is circumvention of a technological protection measure under 17 U.S.C. §1201
  **[unverified: no fetch of the statute or exemptions]**.
- **macbox must refuse to load any Mach-O with `cryptid != 0`.** Accept only developer-built
  binaries: xtool output, which is unsigned or ad-hoc signed and never encrypted
  (`docs/research/xtool.md:3`).
- **Route B is clean on §1201.** It decrypts nothing of Apple's and runs no Apple firmware.
  - Route A has no §1201 problem with IPSW filesystems (not encrypted in modern iOS
    **[unverified]**), but it remains a contract and copyright problem.
- **Third-party SDKs vendored into the user's app.** Firebase and similar are the user's
  licensing concern, not macbox's.

---

## 4. 4 GB budget (no GPU)

Everything here is **[estimate]** unless marked otherwise. Measure with
`docs/research/bench-methods.md` (VmRSS; PSS not yet measured, line 79-80).

| Component | CPU compositor (2x) | + lavapipe/metal2vulkan (2x) |
|---|---|---|
| Linux sandbox base, shell, coreutils | 200–300 MB | 200–300 MB |
| Agent process + macbox MCP (Rust, small) | 300–600 MB (LLM agent CLI dominates) | 300–600 MB |
| Route B runtime: loader, objc4, CF, Foundation, Swift runtime, ICU data (mmapped, about 30 MB file-backed) | 60–120 MB | 60–120 MB |
| UIKit subset + QuartzCore + CG/CT + fonts | 30–60 MB | 30–60 MB |
| SwiftUI shim + OpenAttributeGraph (SwiftUI apps only) | 20–50 MB | 20–50 MB |
| Layer backing stores + 3 frame buffers at 2x | 30–60 MB | 30–60 MB |
| lavapipe + LLVM JIT + metal2vulkan pipeline cache | none | 100–250 MB |
| The app itself | 20–80 MB | 20–80 MB |
| **Runtime subtotal** | **about 160–370 MB** | **about 260–620 MB** |
| Build step: `swift-frontend` + `ld64.lld` peak (sequential; do not overlap with heavy app runs) | 1.0–2.0 GB | 1.0–2.0 GB |
| **Peak total** | **about 1.7–3.3 GB** | **about 1.8–3.5 GB** |

Conclusions:

- **Route B fits in 4 GB** if builds and app runs do not peak at the same time. Run `swift build -j1`
  on 4 GB boxes, or keep a build lock.
- **Route A does not fit.**
  - A booted iOS simulator runs dozens of daemons (launchd_sim, backboardd, SpringBoard and the
    rest) **[unverified count]**, with several hundred MB to over 1 GB of dirty memory
    **[estimate]**.
  - vphone-linux needs a 6–8 GB guest plus about 4 GB for the GPU stack
    (`vphone-linux/docs/KVM.md:15`, `run-vphone.sh:27-28`).
- **Default render scale 2x; offer 1x.** At 3x the backing stores alone grow by about 2.25x
  (+40–90 MB) and composition CPU grows by about 2.25x.
- **Gate lavapipe behind first Metal use** (lazy `MTLCreateSystemDefaultDevice`). The LLVM cost is
  then paid only by apps that need it.
- **Cap lavapipe threads.** Set `LP_NUM_THREADS=2` **[unverified env name for lavapipe; it is
  llvmpipe's]**, so a 2–4 vCPU sandbox does not starve the agent.

---

## Facts (sourced)

- **metal2vulkan is a Metal API on Vulkan**, with an AIR → SPIR-V translator; dual GPL-2.0+/LGPL-3.0+;
  beta 0.2.0; crates `metal2vulkan`, `metal2vulkan-runtime`, `metal2vulkan-air`.
  _source: https://github.com/steelbrain/metal2vulkan; vphone-linux/docs/ARCHITECTURE.md:153-163_
- **reims-vgpu (vphone fork) is the host side of Apple's ParavirtualizedGraphics.** The guest runs
  Apple's PVG Metal driver; upstream reims-vgpu instead has its own device and guest Metal bundle.
  _source: vphone-linux/docs/ARCHITECTURE.md:16-26,123-151; https://github.com/steelbrain/reims-vgpu_
- **metal2vulkan runs on lavapipe** when the Vulkan driver lacks `VK_EXT_external_memory_host`.
  _source: vphone-linux/docs/TROUBLESHOOTING.md:140-144_
- **iOS binary archives have no AIR slice for the paravirtual GPU**, so shaders compile on first use
  (12-113 ms each).
  _source: vphone-linux/docs/PERFORMANCE.md:130-131_
- **vphone defaults to 1x 430x932**, which has about 1/9 of the pixels of 3x.
  _source: vphone-linux/docs/ADVANCED.md:75-81; PERFORMANCE.md:190_
- **Honeykrisp and KosmicKrisp conformance.** Honeykrisp (Asahi) is Vulkan 1.4 conformant;
  KosmicKrisp (Vulkan on Metal 4) is 1.3 and 1.4 conformant.
  _source: rosenzweig.io, asahilinux.org, khronos.org, phoronix.com (links above)_
- **OpenSwiftUI**: MIT, source compatibility only, early development; Linux has the stdout renderer
  only. _source: https://github.com/OpenSwiftUIProject/OpenSwiftUI_
- **swift-corelibs-foundation** is non-Darwin only and has no Objective-C runtime.
  _source: https://github.com/swiftlang/swift-corelibs-foundation_
- **Darling: clean-room UIKit, vendored projects, GPL-3.0.** Its UIKit is clean-room (22 files);
  it vendors OpenSwiftUI, OpenAttributeGraph, OpenRenderBox, OpenCoreGraphics, swift-foundation and
  darling-metal; licence GPL-3.0.
  _source: darling/src/frameworks/UIKit/README.md:1-30; darling/.gitmodules:25-27,448-450,463-520;
  darling/src/CMakeLists.txt:768-772; darling/LICENSE_
- **touchHLE**: HLE with its own frameworks; 32-bit only; MPL-2.0.
  _source: touchHLE/README.md:5,11,49,123_
- **xtool can emit simulator slices** (x86_64 and arm64).
  _source: docs/research/xtool.md:27,74_
- **The Xcode/SDK agreement forbids running Apple Software on non-Apple hardware.**
  _source: xcode.pdf §2.2.A, §2.5, §2.7_
- **The iOS SLA grants use on a single Apple-branded device.**
  _source: iOS18_iPadOS18.pdf §2(a), §2(d)_
- **Corellium timeline**: fair use (2020); DMCA claim dismissed with prejudice by settlement (2021);
  11th Circuit affirmed, unpublished (2023); full settlement (Dec 2023).
  _source: links in §3.2_

## Unknowns

- **metal2vulkan's actual Metal API coverage.** `docs/METAL-COVERAGE.md` returned 404 on `main`.
  Its relation to the darling-metal submodule is also unknown; the submodule is empty in this
  checkout.
- **The exact framework import list of an xtool-built SwiftUI or UIKit app.** No iOS SDK was
  available on this Mac, so `otool -L` / `nm -m -u` could not be run.
  - To do: build `hello-ios` with `xtool dev build --triple arm64-apple-ios-simulator`, then run
    `llvm-otool -L` and `llvm-nm -u` and count `$s7SwiftUI` imports.
  - That count is the SwiftUI-shim scope.
- **Whether xtool's darwin SDK includes a `metal` compiler.** If not, Metal apps built on Linux have
  no `default.metallib`.
- **Whether OpenSwiftUI can be built as module `SwiftUI` with library evolution** without compiler
  issues. Its README mentions "some feature is cut due to known Swift compiler issue".
- **No modern lavapipe numbers** exist at 1170x2532 or 780x1688. The CPU and RSS figures above are
  estimates. Measure with a CA-like quad and blend workload.
- **Darling's AppKit/X11 dependency in its UIKit.** How much must be replaced for a headless memfd
  host is unknown.
- **Legal points not fetched.**
  - The §1201 statute and the current triennial exemptions (security research, jailbreaking) were
    not fetched.
  - Wine's and GNUstep's positions are from background knowledge.
  - The xtool/SDK §2.5 tension needs counsel review.

## Recommendation

1. **Pick Route B (clean-room) and build it on Darling's userland as a separate GPL process.** Do
   not load Apple framework binaries. Route A is barred by SDK §2.5/§2.7 and the iOS SLA §2(a), is
   not rescued by Corellium (unpublished, research-specific, contract not decided), and blows the
   4 GB budget.
2. **Phase 1, UIKit slice (2–4 months after the loader):**
   - headless `UIWindow` host;
   - in-process CPU CoreAnimation compositor into a memfd "IOSurface" at **2x default**
     (configurable 1x or 3x);
   - tap injection via `UIApplication sendEvent:`;
   - screenshot from the memfd;
   - no daemons: stub MobileGestalt, cfprefsd, FrontBoard.
3. **Phase 2, SwiftUI slice (+3–6 months, high risk):**
   - ABI shim = OpenSwiftUI + OpenAttributeGraph rebuilt as module `SwiftUI` with library
     evolution;
   - trap-and-log stubs for unresolved `$s7SwiftUI` symbols;
   - progress metric = unresolved-symbol count across a corpus of sample apps;
   - offer a "compat rebuild" tier (`import OpenSwiftUI`) as an explicitly lower-fidelity fallback
     in the meantime.
4. **Phase 3, Metal (months):**
   - Objective-C `Metal.framework` shim over `metal2vulkan-runtime` (choose the LGPL-3.0 option);
   - lavapipe in no-GPU sandboxes, loaded lazily, with threads capped;
   - honeykrisp/NVIDIA when a GPU exists.
5. **Loader policy and build targeting:**
   - refuse `cryptid != 0`;
   - build the simulator triple matching the host arch (x86_64 or arm64), so no CPU emulation is
     needed on x86_64.
6. **Keep vphone-linux (full iOS in QEMU) as the high-fidelity backend for large hosts.**
   - It is the only path to real UIKit and SwiftUI behaviour today.
   - It carries the same Apple-licence caveats (it runs Apple's iOS on non-Apple hardware) and
     needs about 10–12 GB.
