# osxcross

osxcross (b33c434, build.sh VERSION=3.2.2) is a macOS-only cross toolchain for Linux and BSD. It combines the host clang, a packaged MacOSX SDK tarball, cctools/ld64 (stable and latest flavors) or LLVM tools with ld64.lld (llvm flavor), and a C++ wrapper. The wrapper is installed as `<arch>-apple-darwinNN-clang` symlinks plus the short names o64 and oa64. On Linux, `tools/gen_sdk_package_pbzx.sh <Xcode.xip>` turns Xcode.xip into `MacOSX<ver>.sdk.tar.xz`. It builds xar and pbzx from GitHub, extracts the archive, and packages only the MacOSX*.sdk directories. `build.sh` then installs the toolchain into `$TARGET_DIR` (default `<repo>/target`), with the SDK in `$TARGET_DIR/SDK/MacOSX<ver>.sdk`. iOS is not supported: the SDK packager matches only MacOS/MacOSX SDKs, build.sh maps only macOS SDK versions to darwin targets, and the wrapper rejects any OS in a triple that is not darwin, macosx or macos. The repo has no Rust or cargo guidance and states no build time.

## Facts

- **SDK packaging on Linux (Xcode > 8.0)**: Documented steps: download Xcode; install `clang`, `make`, `libssl-devel`, `lzma-devel`, `libxml2-devel`; run `./tools/gen_sdk_package_pbzx.sh <xcode>.xip`; move the SDK to `tarballs/`. Needs up to 45 GB of free disk; SSD strongly recommended.  
  _source: tpoechtrager_osxcross/docs/building/sdk.md:38-44_
- **gen_sdk_package_pbzx.sh invocation**: Usage `$0 <xcode.xip>` (exits 1 with no argument). It refuses to run on Darwin. Requires `cpio`. It cds to the repo root (`pushd "${0%/*}/.."`) and sources tools/tools.sh.  
  _source: tpoechtrager_osxcross/tools/gen_sdk_package_pbzx.sh:3-16_
- **gen_sdk_package_pbzx.sh steps**: Calls build_xar and build_pbxz, then create_tmp_dir. In TMP_DIR it runs `$TARGET_DIR/bin/xar -xf $XCODE -C $TMP_DIR`, then `$TARGET_DIR/SDK/tools/bin/pbzx -n Content | cpio -i` (both with LD_LIBRARY_PATH+=$TARGET_DIR/lib). It finishes with `XCODEDIR=$TMP_DIR ./tools/gen_sdk_package.sh`, run from the repo root.  
  _source: tpoechtrager_osxcross/tools/gen_sdk_package_pbzx.sh:20-44_
- **xar and pbzx helper builds (need network and git)**: build_xar: git-clones https://github.com/tpoechtrager/xar.git (branch master), then `./configure --prefix=$TARGET_DIR; make; make install`. build_pbxz: clones https://github.com/tpoechtrager/pbzx.git (master) and runs `$CC -O2 -Wall -I $TARGET_DIR/include -L $TARGET_DIR/lib pbzx.c -o $TARGET_DIR/SDK/tools/bin/pbzx -llzma -lxar -Wl,-rpath,$TARGET_DIR/lib`.  
  _source: tpoechtrager_osxcross/tools/tools.sh:781-834_
- **Temp dir for the xip extraction**: TMP_DIR=$BUILD_DIR/tmp_$RANDOM (BUILD_DIR=<repo>/build). It is removed on EXIT unless OC_KEEP_TMP_DIR is set.  
  _source: tpoechtrager_osxcross/tools/tools.sh:474-505; tools/tools.sh:38_
- **gen_sdk_package.sh output**: Compressor: SDK_COMPRESSOR env (gz, bzip2, xz or zip), default xz if available, else bzip2. Command: `tar cf - * | xz -5 - > $WDIR/$SDK$SDK_EXT`, where WDIR=$(pwd), the repo root when called from the pbzx script. Output is `MacOSX<ver>.sdk.tar.xz` (`.sdk` ends up doubled to `.sdk.tar.xz`). It copies the SDK to `mktemp -d /tmp/XXXXXXXXXXX` and adds libc++ headers from `Contents/Developer/Toolchains/XcodeDefault.xctoolchain/usr/include/c++/v1` if missing. LC_ALL=C.  
  _source: tpoechtrager_osxcross/tools/gen_sdk_package.sh:6-56,59,228-279_
- **gen_sdk_package.sh on Linux needs XCODEDIR**: On a non-Darwin host it needs XCODEDIR, and finds the `Xcode*.app` inside it (non-beta preferred). SDKs come from `Contents/Developer/Platforms/MacOSX.platform/Developer/SDKs`. Only the globs `MacOS[0-9]*.sdk` and `MacOSX[0-9]*.sdk` (plus `MacOSX*.pkg`) are packaged, so there is no iPhoneOS SDK.  
  _source: tpoechtrager_osxcross/tools/gen_sdk_package.sh:64-118,186-220_
- **Command Line Tools alternative**: `./tools/gen_sdk_package_tools_dmg.sh <command_line_tools_for_xcode>.dmg` on Linux. gen_sdk_package_tools.sh runs `XCODE_TOOLS=1 ./tools/gen_sdk_package.sh` and needs XCODE_TOOLS_DIR on Linux.  
  _source: tpoechtrager_osxcross/docs/building/sdk.md:68-73; tools/gen_sdk_package_tools.sh:11; tools/gen_sdk_package.sh:144-157_
- **SDK tarball detection in build.sh**: Matches regex `^MacOSX[0-9]+(\.[0-9]+)*u?(\.sdk|-open(-core)?-sdk(-[0-9A-Za-z.]+)*)?\.tar\.(xz|gz|bz2)$` under $TARBALL_DIR (<repo>/tarballs). More than one match without SDK_VERSION is an error.  
  _source: tpoechtrager_osxcross/tools/tools.sh:280-323_
- **apt dependencies (stable and latest flavors)**: `sudo apt-get install bash clang cmake python3 git make patch sed tar gzip xz-utils bzip2 cpio libxml2-dev libssl-dev zlib1g-dev liblzma-dev libbz2-dev`. Optional: `llvm-dev uuid-dev`.  
  _source: tpoechtrager_osxcross/docs/building/dependencies.md:16-31_
- **apt dependencies (llvm flavor)**: `sudo apt-get install bash clang llvm lld git make patch sed tar gzip xz-utils bzip2 cpio`  
  _source: tpoechtrager_osxcross/docs/building/dependencies.md:42-45_
- **Automatic dependency install**: `sudo tools/get_dependencies.sh` runs on Debian: `apt-get install -y bash clang cmake python3 git make patch sed tar gzip xz-utils bzip2 cpio libxml2-dev uuid-dev libssl-dev zlib1g-dev liblzma-dev libbz2-dev llvm llvm-dev lld`  
  _source: tpoechtrager_osxcross/tools/get_dependencies.sh:48-54_
- **Hard requirements checked by tools.sh**: CC defaults to `clang` and CXX to `clang++` unless USESYSTEMCOMPILER is set; both must exist. Also required: sed, make, patch, gunzip. CMAKE defaults to `cmake`.  
  _source: tpoechtrager_osxcross/tools/tools.sh:219-245_
- **build.sh env vars**: BUILD_FLAVOR=stable|latest|llvm; UNATTENDED=1 (no prompts, picks stable if BUILD_FLAVOR is unset); SDK_VERSION; TARGET_DIR; ENABLE_ARCHS="arm64 x86_64"; DEFAULT_DEPLOYMENT_TARGET; JOBS; OCDEBUG=1.  
  _source: tpoechtrager_osxcross/docs/building/osxcross.md:71-82_
- **OSX_VERSION_MIN**: Old name for DEFAULT_DEPLOYMENT_TARGET, still accepted. It must be <= SDK_VERSION and >= 10.6.  
  _source: tpoechtrager_osxcross/build.sh:116-134_
- **Unattended build example**: `SDK_VERSION=26.5 ENABLE_ARCHS="arm64 x86_64" DEFAULT_DEPLOYMENT_TARGET=11.0 TARGET_DIR="$PWD/target-26.5" ./build.sh`; `UNATTENDED=1 BUILD_FLAVOR=latest ./build.sh`  
  _source: tpoechtrager_osxcross/docs/building/osxcross.md:50-69_
- **Prompts in build.sh**: Flavor prompt `Build flavor [1]: ` (read -r). A 'Press enter to start building' prompt appears unless UNATTENDED is set. The llvm flavor asks about cctools lipo unless ENABLE_REPLACEMENT_LIPO=0|1 is set or UNATTENDED=1, which sets it to 1.  
  _source: tpoechtrager_osxcross/build.sh:167-187,266-271,425-444_
- **SDK version to darwin target mapping**: Examples: 14.0->darwin23, 15.0->darwin24, 15.5->darwin24.5, 26.0->darwin25, 26.5->darwin25.5, 27.0->darwin27. SDK >= 11 has archs `arm64 arm64e x86_64 x86_64h` (llvm flavor drops x86_64h). Unknown SDK -> 'Error: Unsupported SDK.'  
  _source: tpoechtrager_osxcross/build.sh:45-104,195-203_
- **Install layout**: TARGET_DIR defaults to $BASE_DIR/target, SDK_DIR=$TARGET_DIR/SDK, BUILD_DIR=$PWD/build, TARBALL_DIR=$PWD/tarballs. The SDK ends up at `$SDK_DIR/MacOSX$SDK_VERSION.sdk`.  
  _source: tpoechtrager_osxcross/tools/tools.sh:37-42; build.sh:543-553_
- **build.sh network fetches**: get_sources git-clones apple-libtapi (1300.6.5, or 1600.0.11.8 for latest without x86_64h), cctools-port `<cctools>-ld64-<ld64>` (986-ld64-711 for stable), apple-libdispatch (main, latest only), and cctools-port lipo-1010.6 (llvm flavor with replacement lipo). SKIP_BUILD skips any project whose name it contains.  
  _source: tpoechtrager_osxcross/build.sh:301,316-318,355,376,391-393,452-454; tools/tools.sh:606-630_
- **Compiler binary names**: For each arch in SUPPORTED_ARCHS the wrapper creates `<arch>-apple-${TARGET}-{clang,clang++,clang++-libc++,clang++-stdc++,clang++-gstdc++,cc,c++}`. arm64 creates both `aarch64-apple-${TARGET}-*` and `arm64-apple-${TARGET}-*`. Shortcuts: i386->o32, x86_64->o64, x86_64h->o64h, arm64->oa64, arm64e->oa64e (e.g. `oa64-clang`, `o64-clang++`). All are symlinks in $TARGET_DIR/bin to `${first_arch}-apple-${TARGET}-wrapper`.  
  _source: tpoechtrager_osxcross/wrapper/build_wrapper.sh:107-173,227-240_
- **Binutils names (llvm flavor)**: The llvm flavor adds `<arch>-apple-$TARGET-{ld,otool,lipo,nm,ar,libtool,install_name_tool,ranlib,strip,objdump,...}` plus unprefixed `otool`, `lipo`, `xcrun`, `xcodebuild`, `sw_vers`, `osxcross-conf`, `osxcross-env`. dsymutil links are created on non-Darwin hosts.  
  _source: tpoechtrager_osxcross/wrapper/build_wrapper.sh:242-288_
- **Binutils names (stable and latest flavors)**: cctools is configured with `--prefix=$TARGET_DIR --target=$(first_supported_arch)-apple-$TARGET`, so its tools are named e.g. `arm64-apple-darwinNN-ar` and `arm64-apple-darwinNN-ld`. Symlinks are then made for the other archs and the aarch64 alias. An unprefixed `lipo` symlink is added.  
  _source: tpoechtrager_osxcross/build.sh:324-335,485-524_
- **first_supported_arch**: First word of SUPPORTED_ARCHS: arm64 for SDK >= 11 unless ENABLE_ARCHS reorders it.  
  _source: tpoechtrager_osxcross/tools/tools.sh:98-100; build.sh:239-248_
- **Autotools note for arm64**: build.sh prints: use `aarch64-apple-$TARGET-*` instead of `arm64-*`, e.g. `CC=aarch64-apple-$TARGET-clang ./configure --host=aarch64-apple-$TARGET`.  
  _source: tpoechtrager_osxcross/build.sh:704-708_
- **osxcross-conf output**: Prints lines `export OSXCROSS_<VAR>="<val>"` for VERSION, BUILD_FLAVOR, DEFAULT_DEPLOYMENT_TARGET, OSX_VERSION_MIN, TARGET, BASE_DIR, SDK, SDK_DIR, SDK_VERSION, TARBALL_DIR, PATCH_DIR, TARGET_DIR, DIR_SDK_TOOLS, BUILD_DIR, CCTOOLS_PATH, LIBLTO_PATH, LINKER_VERSION, SUPPORTED_ARCHS, GCC_TARGET_ARCHS, DEFAULT_ARCH.  
  _source: tpoechtrager_osxcross/wrapper/src/programs/osxcross/osxcross-conf.cpp:39-88_
- **PATH**: `export PATH="$PWD/target/bin:$PATH"`; `osxcross-env` prints a PATH that includes the toolchain.  
  _source: tpoechtrager_osxcross/docs/building/osxcross.md:39-42; docs/using/wrapper.md:88_
- **Wrapper env vars**: MACOSX_DEPLOYMENT_TARGET sets the deployment target (the default for arm64 is at least 11.0). SDKROOT, then OSXCROSS_SDKROOT, select the SDK. OCDEBUG=1|2 traces the wrapper.  
  _source: tpoechtrager_osxcross/docs/using/wrapper.md:112-133; docs/using/toolchain.md:191-205_
- **Triple handling (relevant to rustc's --target passing)**: `--target=<triple>` is honored: it builds for the arch in the triple and links with the osxcross linker. The OS part must be darwin, macosx or macos; anything else fails with "unknown OS '...', expected 'darwin', 'macosx' or 'macos'".  
  _source: tpoechtrager_osxcross/CHANGELOG.md:130-133; wrapper/src/tools/toolchain.cpp:301-313_
- **iOS support**: Not supported. The README lists target archs arm64, arm64e, x86_64, x86_64h and i386 for macOS only. The SDK packager only globs MacOS*/MacOSX* SDKs. sdk.cpp rejects SDK names that do not start with MacOSX. toolchain.h states that a version for 'ios16' is 0.0 (not macOS).  
  _source: tpoechtrager_osxcross/README.md:32-34; tools/gen_sdk_package.sh:186; wrapper/src/tools/sdk.cpp:74; wrapper/src/tools/toolchain.h:265-266; wrapper/src/tools/toolchain.cpp:312-313_
- **Build duration**: No numeric build time in the repo. The xip extraction 'may take several minutes'. The `latest` flavor 'Takes the longest to build'. The `llvm` flavor 'Is the easiest flavor to build'. JOBS defaults to the CPU count.  
  _source: tpoechtrager_osxcross/tools/gen_sdk_package_pbzx.sh:30; README.md:21,26; tools/tools.sh:252-254_
- **Post-build self-test**: build.sh compiles oclang/test.c and test.cpp with each `$ARCH-apple-$TARGET-clang` and `clang++`. The first arch must succeed.  
  _source: tpoechtrager_osxcross/build.sh:680-689_
- **Rust and Open SDK**: The Open SDK (MacOSX<VER>-open-sdk-<hash>.tar.xz) has link stubs that are 'enough for languages that declare what they use themselves, such as Rust with the crates winit, wgpu and wry'. It has no Foundation or AppKit headers.  
  _source: tpoechtrager_osxcross/docs/building/sdk.md:92-94,101-104_

## Unknowns

- The repo has no cargo `.cargo/config.toml` or Rust linker guidance (grep for rust/cargo only finds Open SDK mentions). The cargo config in the recommendation is inferred, not cited.
- No numeric build time or disk/RAM requirement for build.sh. The only figure is 45 GB of disk for the xip packaging path.
- Whether the latest Xcode (26.x or 27) .xip still uses the xar + pbzx 'Content' layout. The script assumes it, but no test fixtures confirm it.
- The exact version of the SDK packaged from a given Xcode.xip. It depends on the SDK directory name inside Xcode, e.g. MacOSX26.5.sdk.
- Whether rustc's linker invocation (it passes `-arch arm64`, `-mmacosx-version-min` or `--target=arm64-apple-macosx`) works with the wrapper in every case. The CHANGELOG says triples with macosx/macos are accepted, but there is no Rust-specific test.
- There is no iOS path at all. iOS builds must come from xtool or another tool, not osxcross.

## Recommendation

Treat osxcross as the macOS-only part of macbox, and use xtool for iOS. Suggested Rust integration:

1) SDK packaging: `fn package_sdk_from_xip(osxcross_dir: &Path, xip: &Path) -> Result<PathBuf>`. It runs `bash <osxcross_dir>/tools/gen_sdk_package_pbzx.sh <abs xip>` with cwd=osxcross_dir. Make sure clang, make, cpio, libxml2-dev, libssl-dev, liblzma-dev and git (network to github.com) are present, and that about 45 GB is free. Optionally set SDK_COMPRESSOR=xz. Then glob `<osxcross_dir>/MacOSX*.sdk.tar.xz` (written to the repo root) and move the file into `<osxcross_dir>/tarballs/`. Parse the version with the same regex as tools.sh:290.

2) Build: `fn build_osxcross(osxcross_dir: &Path, opts: BuildOpts{flavor: Flavor, sdk_version: Option<String>, target_dir: PathBuf, archs: Vec<String>, min_macos: String, jobs: Option<u32>}) -> Result<OsxcrossConf>`. Run `./build.sh` with env UNATTENDED=1, BUILD_FLAVOR=llvm (fewest dependencies: clang llvm lld git make patch sed tar gzip xz-utils bzip2 cpio) or stable, SDK_VERSION, TARGET_DIR, ENABLE_ARCHS="arm64 x86_64", DEFAULT_DEPLOYMENT_TARGET=11.0 and JOBS. With UNATTENDED=1, the llvm flavor's lipo prompt is answered automatically; set ENABLE_REPLACEMENT_LIPO=0 or 1 to choose explicitly. Stream the logs and show no fixed time estimate.

3) Discovery: `fn read_osxcross_conf(target_dir: &Path) -> Result<OsxcrossConf>`. Run `<target_dir>/bin/osxcross-conf` and parse its `export OSXCROSS_KEY="val"` lines into a struct: TARGET (e.g. darwin25.5), SDK, SDK_VERSION, SUPPORTED_ARCHS, DEFAULT_ARCH, DEFAULT_DEPLOYMENT_TARGET.

4) Rust linking (inferred, not in the repo): put `<target_dir>/bin` on PATH, and write a cargo config or set env vars per target. For aarch64-apple-darwin: `CARGO_TARGET_AARCH64_APPLE_DARWIN_LINKER=aarch64-apple-<TARGET>-clang` (or `oa64-clang`), `CC_aarch64_apple_darwin=aarch64-apple-<TARGET>-clang`, `CXX_aarch64_apple_darwin=aarch64-apple-<TARGET>-clang++`, `AR_aarch64_apple_darwin=aarch64-apple-<TARGET>-ar`. For x86_64-apple-darwin, use the same with `x86_64-apple-<TARGET>-*` (or `o64-clang`). Also set MACOSX_DEPLOYMENT_TARGET (>= 11.0 for arm64), and SDKROOT=<target_dir>/SDK/MacOSX<ver>.sdk for crates that probe it. Provide `fn cargo_env_for(conf: &OsxcrossConf, rust_triple: &str) -> Vec<(String,String)>` that maps arm64 to the `aarch64-apple-` prefix. After linking, sign or ad-hoc sign with rcodesign.

5) Guard: reject any iOS request on the osxcross path with a clear error ('osxcross supports macOS SDKs only'). The wrapper would fail anyway with "unknown OS ... expected 'darwin', 'macosx' or 'macos'".
