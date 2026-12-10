# WebDriverAgent on vphone without a Mac at run time

`macbox-vphone` can start WebDriverAgent (WDA) in the iOS guest by itself. The guest runs under
vphone-linux QEMU, and once that works the vphone backend's `ui_tree` and `type_text` work with no
other setup. The steps copy vphone-ios-runner's `ci/wda-up.sh` and `wda/install-wda.js` (MIT,
commit `4153cd3`, summarised in [research/vphone-ios-runner.md](research/vphone-ios-runner.md)).
There is one change: the `.xctestconfiguration` that the runner builds on macOS
(`wda/make-xctestconfig.swift`) is generated on the host by [`macbox-xctest`](XCTEST.md)
(`XcTestConfiguration::standalone_wda`).

Code: `crates/macbox-vphone/src/wda.rs` (`bring_up`), called from `VphoneBackend::boot`.

## What you still need, once

These cannot be made on Linux. Each one holds Apple software, so keep them private.

1. **A guest with the patched developer disk image (DDI) in `/var/jb/Developer`.**
   - Extract the DDI (`private-workflows/extract-ddi.yml`, macOS runner).
   - Patch it (`ddi/patch-ddi.py`).
   - Copy it in and write the testmanagerd launchd job (`ddi/ddi-install.js`).
   - Do this once per VM (runner `docs/02-from-scratch.md` §3-4). macbox does not do these steps. At every boot it only reloads the job (below).
2. **A prepared WebDriverAgent**: the `WebDriverAgentRunner-Runner.app` directory, or the `.ipa`
   that `wda/prepare-wda.py` writes. Two parts of it must be done on a Mac:
   - Build it unsigned with `xcodebuild build-for-testing`, using the **same Xcode as the DDI**
     (runner `private-workflows/build-wda.yml`). A WDA built with another Xcode asks for
     `com.apple.testmanagerd`, which the newer testmanagerd does not offer (runner
     `docs/03-webdriveragent.md:50`).
   - Run `wda/prepare-wda.py WebDriverAgentRunner.ipa DDI_PATCHED_ROOT WDA-vphone.ipa`. It works on
     Linux and needs `rcodesign`. It changes the plug-in id to
     `com.facebook.WebDriverAgentRunner.xctrunner.tests`, adds the DDI frameworks and dylibs that
     the app lacks, and signs the executable with `get-task-allow`. macbox does not do these fix-ups.

   For a `.app` directory, macbox checks the plug-in id before doing anything. An unprepared app
   gets `Error::Unsupported` with this explanation. An `.ipa` is not inspected.
3. **The port forward**: set `[vphone].wda_port`. macbox then adds
   `-nic user,model=virtio-net-pci,hostfwd=tcp:127.0.0.1:<wda_port>-:8100`
   (`crates/macbox-vphone/src/launcher.rs`). The forward exists only if QEMU was started by macbox
   or with that argument.

### Can appium's prebuilt WDA be used?

appium publishes unsigned prebuilt bundles as GitHub release assets of
[appium/WebDriverAgent](https://github.com/appium/WebDriverAgent/releases). That repository now
says it is "only for pre-built WDA downloads"; development moved to the appium-ios monorepo. The
iOS device asset is `WebDriverAgentRunner-Runner.zip` (`release.config.mjs`,
`.github/workflows/publish.js.yml:38`). It is built by `Scripts/ci/build-real.sh` with
`xcodebuild build-for-testing ... CODE_SIGNING_ALLOWED=NO ARCHS=arm64`. **It is not a drop-in
input here, and it is untested with vphone:**

- It is a zip of `WebDriverAgentRunner-Runner.app` itself, with no `Payload/`. Its
  `Frameworks/*` was removed on purpose (`build-real.sh`: "so XCTest dependencies resolve from the
  real device's developer support libraries"). The configuration macbox generates points
  `automationFrameworkPath` at `<app>/Frameworks/XCTAutomationSupport.framework`, as the runner's
  does. In the DDI that framework is under `Library/PrivateFrameworks`, and `prepare-wda.py` adds
  frameworks only from the DDI's `Library/Frameworks` and `usr/lib`.
- It is built with Xcode 16.4 (`publish.js.yml:22`). The runner's DDI comes from Xcode 26.6.
  Because of the same-Xcode rule above, the DDI would then have to come from Xcode 16.4.
- It still needs `prepare-wda.py`, which expects a `Payload/` `.ipa`.

Passing a `.zip` gets `Error::Unsupported` with this explanation. Building WDA once on any Mac, or
on a GitHub macOS runner with the runner's `build-wda.yml`, is the supported route.

## Configuration

`VphoneConfig` (macbox-core) has no field for the app yet and rejects unknown keys, so the
settings come from the environment (`WdaOptions::from_env`), or from
`VphoneBackend::set_wda_options`:

| Variable | Default | Meaning |
|---|---|---|
| `MACBOX_VPHONE_WDA` | on | `0`/`off` skips the bring-up at boot |
| `MACBOX_VPHONE_WDA_APP` | none | prepared `WebDriverAgentRunner-Runner.app` or `.ipa` on the host |
| `MACBOX_VPHONE_WDA_REINSTALL` | off | `1` installs `..._APP` even if WDA is installed |
| `MACBOX_VPHONE_WDA_ATTEMPT_S` | 75 | the runner's `WDA_ATTEMPT_S` |
| `MACBOX_VPHONE_WDA_STUCK_S` | 90 | the runner's `WDA_STUCK_S` |
| `MACBOX_VPHONE_WDA_LAUNCH_SCRIPT_MS` | 40000 | the runner's `WDA_LAUNCH_SCRIPT_MS` |

When `wda_port` is set and the bring-up is on, `boot()` fails if WDA does not come up. Setting
`wda_port` asks for WDA. To manage WDA yourself, set `MACBOX_VPHONE_WDA=0`, or have WDA already
serving: when it is, nothing is sent to the guest.

## What `boot()` does

After vphoned answers and the screen is unlocked:

| # | Step | Runner source (`4153cd3`) |
|---|---|---|
| 0 | `GET http://127.0.0.1:<wda_port>/status` (4 s). If it succeeds, stop: no RPC is made | `ci/wda-up.sh:212` |
| 1 | `services.load {paths:["/var/jb/Developer/LaunchDaemons/com.apple.dt.testmanagerd.plist"], override:true}`. The reply is logged and ignored, as the runner does; an unknown-method error is returned | `ci/wda-up.sh:48`; plist from `ddi/ddi-install.js:67` |
| 2 | `apps.info {bundle_id:"com.facebook.WebDriverAgentRunner.xctrunner"}` → `bundle_path`, `data_path` | `ci/wda-up.sh:9,68`; `wda/install-wda.js:17-20` |
| 2b | If step 2 failed (an RPC error) or a reinstall was asked for: upload the `.ipa` to `/var/root/Library/Caches/<name>.ipa`, run `apps.install {path}` (600 s), then `apps.info` again | `wda/install-wda.js:13-15` |
| 3 | `PUT /v1/files/content?path=<data_path>/tmp/wda.xctestconfiguration` with `macbox_xctest::encode(standalone_wda(bundle_path, random UUID))` | `ci/wda-up.sh:68-73` |
| 4 | `script.eval {source, timeout_ms:40000}`, RPC timeout 70 s. `source` is the runner's FrontBoard script: `XCTestManagerVariant=DDI`, `XCTestConfigurationFilePath`, `USE_PORT=8100`, `NSUnbufferedIO=1`, stdout and stderr in `<data_path>/tmp/wda-std{out,err}.txt`, `__UnlockDevice`, `openApplication`, `sleep(6)`, then `print("launch requested, pid …")` | `ci/wda-up.sh:75-105,202` |
| 5 | Poll `/status` every second. Every third poll, `processes.list {}` checks WDA's process, by pid or else by the name `WebDriverAgent`. A process seen and then gone means a quiet end, so relaunch. A process up for `STUCK_S` without `/status` is stuck | `ci/wda-up.sh:107-128,210-228` |
| 6 | Before relaunching a stuck WDA: run the FrontBoard terminate `script.eval` (`timeout_ms:20000`), then `apps.terminate {bundle_id}`. If FrontBoard still reports a pid, run `services.kickstart {label:"com.apple.SpringBoard", kill:true, force:true}`, wait 15 s and `screen.unlock`. Then wait 5 s | `ci/wda-up.sh:139-153,186-200` |
| 7 | 4 launches at most, then `Error::Timeout`, which names the guest stdout and stderr files | `ci/wda-up.sh:184,243` |

Details:

- The `script.eval` reply is searched as text for `launch requested`, `pid N` and
  `after terminate: N`, as the runner greps it. Its JSON shape is not relied on.
- Paths are put into the scripts as JSON string literals, so a quote in a path cannot break the
  script.
- When `.app` is given as a directory, it is packed into a stored zip
  (`Payload/<name>.app/...`, mode `0100755`, 2026-01-01 timestamps, as `prepare-wda.py:91-97` writes
  them; symlinks become Info-ZIP symlink entries). It is uploaded as
  `/var/root/Library/Caches/<name>.ipa`.
- The configuration is uploaded at every bring-up, because it embeds the install path, and that
  path changes on reinstall (runner `docs/03-webdriveragent.md:60`).
- `VphoneBackend::wda_bring_up()` returns what the last bring-up did: install path, data path,
  configuration path, session UUID and number of launches.

Not done, on purpose:

- The runner's optional `FBLaunchWatchdogScale` step (`ci/wda-up.sh:50-62`). On slow hosts, set
  it yourself with `settings.set` and restart SpringBoard.
- Location simulation (`:63-65`), which is a test fixture.
- Crash-report diagnostics (`:154-180`).

## Verified and not verified

**Verified against a fake vphoned** (unix-socket fake from `vphoned.rs`, plus a fake WDA `/status`
server; `cargo test -p macbox-vphone`, run outside the sandbox because the fake binds a unix
socket):

- The exact RPC order: `services.load`, `apps.info`, `PUT` of the `.ipa`, `apps.install`,
  `apps.info`, `PUT` of the configuration, `script.eval`, then `processes.list`/`script.eval`.
- The params of each RPC.
- The decoded `PUT` paths.
- The configuration bytes: they equal `encode(standalone_wda(bundle_path, uuid))` and decode back
  with `macbox_xctest::decode`.
- The launch script text.
- A relaunch after a silent first launch.
- The stuck path, with the terminate script, `apps.terminate`, SpringBoard kickstart and unlock.
- No RPCs when WDA already serves.
- An unknown `script.eval` method gives `Error::Unsupported`.
- A missing app gives a config error that names `MACBOX_VPHONE_WDA_APP`.
- `boot()` wiring, including the opt-out.
- The `.ipa` layout, also checked with `unzip -t`.
- An `.ipa` input is uploaded byte for byte to `/var/root/Library/Caches/<name>.ipa` before
  `apps.install`.
- A process list that stops answering after WDA was seen is bounded by `STUCK_S`, so `boot()`
  cannot hang. The runner instead relies on its QEMU-alive check and the CI job limit.

**Needs a real guest (IPSW plus a prepared WDA and DDI) to verify:**

- Whether WDA starts with the configuration from `macbox-xctest` instead of Xcode's own
  `NSKeyedArchiver` output. The field values match `make-xctestconfig.swift`. Fields that the
  script leaves at Xcode's class defaults use macbox-xctest's defaults; see [XCTEST.md](XCTEST.md).
- What `apps.info` returns for an app that is not installed. Any RPC-level error is taken to mean
  "not installed"; transport errors and timeouts are returned.
- Whether `apps.install` accepts the stored, uncompressed zip that is packed from a `.app`
  directory. The runner sends a deflated zip.
- Timings on the host: whether 75 s and 90 s are enough, and the first-launch-dies behaviour.
- Whether `services.load` still succeeds when testmanagerd is already loaded. The runner ignores
  its reply, and so does macbox.
