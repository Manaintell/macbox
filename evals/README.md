# macbox end-to-end evals

An eval suite that checks macbox the way an AI agent uses it: build an app inside a Linux
sandbox, run it, drive it (through `macbox mcp` or the `macbox` CLI), and check the result with
objective assertions. Every run uses a fresh [E2B](https://e2b.dev) sandbox and the **committed**
code only. The result is a scored report.

## Running it

You need Node 18+, the `e2b` npm package (2.x) and an E2B API key with access to the
`macbox-darling-6g` / `macbox-darling` templates (`templates/e2b-darling`).

```sh
# The e2b SDK is resolved through NODE_PATH (or E2B_SDK_DIR=<dir containing node_modules/e2b>).
export NODE_PATH=<scratch>/e2b/node_modules
# API key: $E2B_API_KEY, else projectApiKey in ~/.e2b/config.json. It is never printed.
node evals/run.mjs                                   # all scenarios
node evals/run.mjs --scenario electron-todo --scenario mcp-contract
node evals/run.mjs --template macbox-darling         # 2 vCPU / 4 GB instead of 4 vCPU / 6 GB
node evals/run.mjs --out <dir> --ref <commit> --no-retry
node evals/run.mjs --list                            # scenario names and what they prove
```

A full run took 6.2 minutes of wall time in one `macbox-darling-6g` sandbox (2026-12-10): about 1 minute of setup, 2 minutes for electron-todo and 2 minutes for uikit-tap. The run:

1. Resolves `--ref` (default `HEAD`) to a SHA and makes `git archive --format=tar.gz <sha>`. Uncommitted
   changes in the working tree are never tested. The SHA is recorded in `summary.json`.
2. Creates one sandbox (metadata `suite=macbox-evals`, `run=<timestamp>`), uploads the archive and
   `evals/lib` + `evals/fixtures`, installs a minimal Rust toolchain with rustup and runs
   `cargo build -p macbox-cli` **once**. Every scenario uses that binary (`/usr/local/bin/macbox`).
3. Runs the scenarios in order. A scenario with status `fail` is run once more in the same sandbox
   to rule out a flake (`--no-retry` turns this off). Both attempts are kept and the last one is
   scored.
4. Kills the sandbox (in `finally`, and on SIGINT/SIGTERM).

Results go to `evals/results/<timestamp>/`:

| File | What |
|---|---|
| `report.md` | summary table, pass rate, every assertion (expected / actual), timings, memory, links to screenshots |
| `summary.json` | the same, machine-readable |
| `<scenario>/result.json` | the scored attempt, plus a list of all attempts |
| `<scenario>/attempt-N/` | `result.json`, screenshots, app logs, MCP transcripts, build logs |
| `sandbox.log` | every command run in the sandbox with its output tail, exit code and time |

Each result is `{scenario, status, passed, assertions: [{name, passed, expected, actual, known_issue?}], timings_ms, rss_mb, notes, ...}`.

### Status and scoring

| Status | Meaning |
|---|---|
| `pass` | every assertion passed |
| `fail` | at least one assertion failed that is not a documented known issue, or the scenario threw |
| `known_issue` | the only failing assertions are marked as a documented bug, and the failure matches that bug's signature exactly (for example, before the AppKit focus fix, darling-mac-notes adding exactly the first of three notes). Anything else is `fail`. |
| `skipped` | the scenario could not run for an external reason, named in `skip_reason` (for example a download that failed) |

Pass rate = pass / (pass + fail). `known_issue` and `skipped` are reported but are not in the
numerator or the denominator.

## Scenarios

| Scenario | How it is driven | What it proves |
|---|---|---|
| `mcp-contract` | `macbox --backend darling mcp` over stdio | `initialize` works. `tools/list` holds exactly the tools declared with `#[tool(...)]` in `crates/macbox-mcp/src/server.rs` at the tested commit, read from the source, not hard-coded. Each tool has a description and an object `inputSchema`. An unsupported op (darling `ui_tree`), a negative coordinate, a missing path and an empty bundle id each return a `tools/call` result with `isError: true` and a `Hint:` line. An unknown tool returns a JSON-RPC error. The server still answers `status` afterwards and exits 0 when stdin closes. |
| `toolchain` | `runtime/tests/darwin-bins/run_tests.sh` | The clean-room macOS x86_64 toolchain (`mac-cc`) builds C, Objective-C and AppKit tests on Linux, and they run under Darling: all checks pass (17 of 17: C, Foundation, files, async, AppKit controls, layout and tables). |
| `darling-mac-notes` | `macbox --backend darling` CLI: `boot`, `install`, `launch`, `status`, `screenshot`, `tap`, `type`, `logs`, `ui-tree`, `terminate`, `shutdown` | `examples/darling-notes/NotesApp.m` compiles on Linux (`mac-cc`) into a Mach-O x86_64 executable and is bundled (`mac-bundle`). The scenario builds `runtime/fidelity`'s `MacboxTheme.backend` and the inspector dylib in the sandbox and points the backend at them (`MACBOX_APPKIT_THEME`, `MACBOX_INSPECTOR_DYLIB`); the backend must install the theme bundle into the prefix. It also installs runtime/fonts' open-font map and `libmacbox-fonts.dylib` system-wide (`install-fonts.sh`, once per sandbox), so the backend injects the fonts shim next to the inspector. Input is pixel only (tap the field, type, tap "Add note", 3 times). Pass needs all 3 `ADD <text>` lines in order (app stdout from macbox's per-app log), no dyld `could not load inserted library` line, `ui-tree` reading `Notes: 3`, `macbox logs`, pixel differences between screenshots, and no new zombie `mldr` after `terminate`. No known issue: the AppKit focus bug is fixed by the theme bundle. |
| `darling-mac-notes-inspector` | `macbox --backend darling` CLI plus `macbox-darling`'s `ElementActions` (through `cargo run -p macbox-darling --example inspect`, built in the sandbox) | The same app through `runtime/inspector`, with the AppKit fixes switched **off** (`MACBOX_APPKIT_FIXES=off`, `MACBOX_APPKIT_THEME=off`), so it passes on stock Darling AppKit. `macbox ui-tree` must contain the `Add note` Button with an on-screen frame; `set_text` (by the TextField's inspector `path`) + `press_element("Add note", role Button)` 3 times must answer ok via the inspector, give 3 `ADD` lines in order and `Notes: 3` in `ui-tree`; no new zombie `mldr` after `terminate`. Exported as `inspectorScenario` from `scenarios/darling_notes.mjs`; `run.mjs` must import and list it to run it. |
| `electron-todo` | `macbox build`, then `macbox --backend electron mcp` | An Electron app written in the sandbox (`fixtures/electron-todo`: an input with `aria-label="New todo"`, an "Add" button, an "Items: N" counter) is built with `macbox build` (electron-builder `--linux dir`). Through MCP: `boot` → `install` → `launch` → `ui_tree` (input and button present) → three times `tap_element "New todo"` → `type_text` → `tap_element "Add"` → `ui_tree` shows "Items: 3" and all three texts → `screenshot` (pixels changed) → `logs` (the app's `ADD` console lines). Then `macbox build --platform macos` makes an unsigned `.app` on Linux, and its main executable must be Mach-O x86_64 or arm64. |
| `electron-observe-act` | `macbox --backend electron mcp`, batched tools | Against the electron-todo build (reused, or built if that scenario did not run): `tools/list` has `observe`, `act` and `wait_for`. One `observe` with `only_interactive` lists the `"New todo"` field and the `"Add"` button with frames (`"label" @center_x,center_y wxh`), leaves out static text, and includes a screenshot. One `act` batch runs `tap_element "New todo"`, then `type`, then `tap` at the Add button's centre computed from the observe frame, then `wait_for_element "Items: 1"`. Each step must report `N. ok`, and its attached observe must show "Items: 1" and the item. Then `observe since:"last"` must report unchanged parts. |
| `publish-dry-run` | `macbox publish --dry-run` | It runs on a synthetic but real iOS app made in the sandbox: an arm64 iOS Mach-O linked with clang + `ld64.lld` against a `libSystem` `.tbd` stub, a self-signed "Apple Distribution" p12 made with `openssl`, a profile (the plist in a CMS-like wrapper), and an Xcode identity JSON. It uses the upstream `rcodesign` release binary, falling back to `cargo install apple-codesign`. Asserted: the run ends either with exit 0 or stopped at the ipa preflight with only `signer-not-apple` (newer macbox rejects the self-signed, non-Apple certificate, which is correct; the note records which happened). Also asserted: the `.app` preflight ran, packaging is reached, nothing is uploaded, and an `.ipa` is written with `Payload/EvalApp.app/Assets.car`, `embedded.mobileprovision` and `_CodeSignature`. Also asserted: `Info.plist` gets `CFBundleIconName`, the DT* stamps and `ITSAppUsesNonExemptEncryption`; the executable has a CMS signature; and the signed-ipa preflight ran. The notes record the `.app` preflight findings. Those are the missing icon and `Assets.car`, which packaging then adds from `--icon`. |
| `uikit-tap` | `runtime/ios/scripts`, then `macbox --backend darling` CLI | Darling's UIKit is built from source on Linux (`setup_sdk.sh`, `build_uikit.sh`, Darling HEAD pinned as in `runtime/ios/PLAN.md`) and installed in the prefix. `apps/uikit_tap.m` is bundled and launched through macbox. The blue button is found in a screenshot and tapped twice with `macbox tap`. The log must show `TAP 1` and `TAP 2`, a tap outside the button must not count, and the label change must show as a pixel difference. The source download has a 20-minute time box; past it, or if the download fails, the scenario is `skipped`. |

The scenarios share one sandbox and run in this order. `uikit-tap` is last because
`install_uikit.sh` restarts Darling and changes its prefix. Each darling scenario uses its own
`MACBOX_DARLING_STATE` directory and shuts its session down at the end.

## Adding a scenario

1. Create `evals/scenarios/<name>.mjs` exporting `{ name, description, async run(ctx) }`.
2. In `run`, use:
   - `ctx.box.sh(cmd, { timeoutMs })` to run a command in the sandbox. It returns
     `{code, stdout, stderr, ms}` and never throws on a non-zero exit. A command that leaves a
     daemon behind must send its stdin, stdout and stderr to files; otherwise the call waits for
     pipe EOF.
   - `macbox(box, args, { env })` from `lib/common.mjs` for the CLI, and
     `runMcp(ctx, { backend, steps, tag })` for an MCP session (step format: top of
     `lib/mcp_driver.py`; `step(transcript, label)` picks a step's result).
   - `ctx.check(name, passed, expected, actual, { knownIssue })` for each assertion. Pass
     `knownIssue` only when the observed failure matches a documented bug exactly.
   - `ctx.time(key, fn)` for timings, `ctx.artifact(remotePath, name)` /
     `ctx.saveText(name, text)` for artifacts, `ctx.note(text)`, and `ctx.skip(reason)` for
     external blockers only.
   - Set `ctx.mem = await ctx.box.memory()` at the scenario's busiest point.
3. Put fixed inputs in `evals/fixtures/<name>/` (they are uploaded to `/home/user/evals/fixtures`).
4. Register the scenario in the `SCENARIOS` list in `run.mjs` (order matters for shared state) and
   add a row to the table above. If it needs a "key value" in the report table, add it to
   `keyValues()`.

## Cost and hygiene

- One sandbox per run, about 6-8 sandbox-minutes on `macbox-darling-6g`. Most of that is the
  Darling source clone for UIKit (about 100 s), npm/Electron downloads and the Rust build (about 55 s).
- Nothing is written outside `evals/results/` locally, apart from the temporary source archive
  in the OS temp directory, which is deleted at the end.
- No Apple software, credentials or certificates are used. The p12 and the profile are synthetic
  and made fresh in the sandbox.
