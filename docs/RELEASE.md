# Release builds on a Mac host

macbox agents run in Linux sandboxes. A signed App Store, TestFlight or ad-hoc build still needs Apple's `xcodebuild`, so the release flow sends the project to a Mac that runs [`macbox-host`](../hosts/macbox-host/README.md). That Mac can be your own Mac or an EC2 Mac instance. The host archives and exports the project there, and the signed artifact comes back to the sandbox.

```
Linux sandbox (agent)                                Mac host (macbox-host + Xcode)
─────────────────────                                ──────────────────────────────
collect files, SHA-256 each ──manifest──────────▶   compare with workspace src/
                            ◀──missing paths──────
tar only missing files      ──PUT …/files (≤64 MiB each)──▶ validate + extract
start build                 ──POST …/build────────▶  xcodebuild archive
follow log                  ◀──GET /v1/jobs/:id/log (long-poll)── xcodebuild -exportArchive
download .ipa / .pkg        ◀──GET …/artifacts/:name?offset&length── (ranged, SHA-256 checked)
```

> **What has really run.** The Rust client was tested against an in-process mock host and against a real `macbox-host` built from this repo, on a Mac with only the Command Line Tools. That covered health, info, simulator (`503 simctl_unavailable`), workspace create and delete, manifest, a real 20 MB tar upload, the path-traversal rejection, and the build job. The build job failed cleanly with `xcodebuild_unavailable`, because `xcrun --find xcodebuild` exits 72 without Xcode. In the Swift test suite, the host's real TCP server also carried a 3 MiB tar upload, a full build job (with a fake xcodebuild) and a 5 MiB ranged artifact download whose SHA-256 matched. **`xcodebuild archive` / `-exportArchive` has never run against this code.** Test it on a Mac with Xcode before you rely on it.

## 1. Prepare the Mac

You need either your own Mac (Apple silicon or Intel, macOS 14 or later) or an EC2 Mac Dedicated Host.

1. **Install Xcode** from the App Store or developer.apple.com and accept its license. Then select it:

   ```sh
   sudo xcode-select -s /Applications/Xcode.app
   ```

   The Command Line Tools alone are not enough. macbox never downloads or ships Xcode; you install it yourself under Apple's terms.
2. **Set up signing**, using one of these:
   - **Automatic signing with an App Store Connect API key** (best for unattended hosts):
     1. Create a key in App Store Connect (Users and Access > Integrations).
     2. Copy `AuthKey_<KEYID>.p8` onto the host, for example `~/keys/`, with mode `0600`.
     3. Pass it as `authentication_key` (a path **on the host**) together with `allow_provisioning_updates: true`.

     xcodebuild's `-authenticationKeyPath/-authenticationKeyID/-authenticationKeyIssuerID` flags authenticate it without an Apple ID being signed into Xcode. This is described in Apple developer forum threads that quote `xcodebuild`'s help text ([1], [2]); the man page itself was not consulted here. Forum reports also describe failures for some account types, such as Developer ID or Enterprise "cloud signing" ([3]), and one poster found that the key works for `-exportArchive` but not for `archive` ([2]). None of this was verified here.
   - **Manual signing**: import the distribution certificate and private key into the service user's login keychain, and install the provisioning profiles. Then pass `signing_style: "manual"` and `provisioning_profiles` (bundle id → profile name).
3. **Run `macbox-host` as a LaunchAgent** of a dedicated, auto-login user (see the host README). Give it a token of at least 32 characters, and keep the default loopback bind.
4. **Check** that `/v1/info` shows `"workspaces": {"xcodebuild_available": true, ...}`.

**EC2 Mac notes:**
- EC2 Mac instances run only on Dedicated Hosts, "with a minimum allocation period of 24 hours before you can release the Dedicated Host" ([7]). AWS also warns not to enable FileVault on them ([7]).
- Reach the host through **SSH port forwarding** (`ssh -N -L 7420:127.0.0.1:7420 ec2-user@host`) or a private network. Never expose port 7420 to the internet: the daemon has no TLS.
- Granting Accessibility and Screen Recording (needed only for UI automation, not for builds) requires a GUI session once; see the host README.

## 2. Release from Rust

```rust
use macbox_hostclient::{HostClient, ReleaseOptions, ExportMethod, SigningStyle, AuthenticationKey, release_with_report};

let host = HostClient::new("http://127.0.0.1:7420", std::env::var("MACBOX_HOST_TOKEN")?)?;
let mut o = ReleaseOptions::new(host, "/work/MyApp", "MyApp");   // project dir, scheme
o.export_method = ExportMethod::AppStore;      // app-store | ad-hoc | development | enterprise | developer-id | mac-application
o.team_id = Some("ABCDE12345".into());
o.signing_style = Some(SigningStyle::Automatic);
o.allow_provisioning_updates = true;
o.authentication_key = Some(AuthenticationKey {
    path: "/Users/macbox/keys/AuthKey_ABC123.p8".into(),   // on the HOST
    key_id: "ABC123".into(),
    issuer_id: "69a6de7e-…".into(),
});
o.build_settings.insert("CURRENT_PROJECT_VERSION".into(), "42".into());
o.workspace_id = previous_workspace_id;         // reuse → incremental upload + warm DerivedData
o.on_log = Some(std::sync::Arc::new(|t: &str| print!("{t}")));
let report = release_with_report(o).await?;
println!("{} ({} files uploaded, {} unchanged)", report.artifact.path.display(),
         report.sync.files_uploaded, report.sync.unchanged);
// keep report.workspace.id for the next release
```

`release(opts) -> Result<Artifact>` is the short form. Its steps:

1. `GET /v1/info`: check workspace support and `xcodebuild_available`. Set `require_xcode = false` to skip the Xcode check.
2. Collect the project's files locally. The project is a single top-level `.xcworkspace` if there is one, otherwise a single `.xcodeproj`; set `project` to override this.
3. Create the workspace, or reuse `workspace_id` (it is recreated if the host forgot it). Then sync the files (see below).
4. `POST /v1/workspaces/:id/build` with typed fields only. Then follow `GET /v1/jobs/:id/log?wait_ms=10000` until the job finishes. On failure you get `HostError::BuildFailed { job_id, error, log_tail }`.
5. Download the preferred artifact into `output_dir`, which defaults to `<project>/build/macbox-release/`. iOS prefers `ipa`, then `app_zip`, `pkg`, `zip`, `dmg`; macOS prefers `pkg`, then `app_zip`, `dmg`, `zip`, `ipa`. The download goes in 16 MiB ranges to `<name>.part`, its SHA-256 is checked against the host's record, and the file is renamed on success.

The host builds this command line itself (documented in API.md "Workspaces and builds"):

```
xcrun xcodebuild -project|-workspace … -scheme S -configuration Release -destination generic/platform=iOS
      -derivedDataPath <ws>/DerivedData -archivePath <job>/App.xcarchive [signing flags] archive
xcrun xcodebuild -exportArchive -archivePath … -exportPath <job>/export -exportOptionsPlist <job>/ExportOptions.plist
```

`ExportOptions.plist` is generated from the request: `method`, `destination=export`, `teamID`, `signingStyle`, `uploadSymbols` and `provisioningProfiles`. Xcode 15.3 renamed the export methods `app-store` → `app-store-connect`, `ad-hoc` → `release-testing` and `development` → `debugging`, and deprecated the old names. Sources for the rename are Apple developer forum posts, third-party tooling docs ([4], [5]) and a reported CI error from Xcode 15.4, "`ad-hoc` is deprecated. Use `release-testing` instead" ([6]). The host reads `xcodebuild -version` and writes the new names on Xcode 15.3 or later, the old ones before that. This mapping has not been verified against a real Xcode.

**Uploading to App Store Connect / TestFlight** is not part of this flow; the export uses `destination: export`. The App Store publishing workflow lives in `crates/macbox-publish` ([PUBLISHING.md](PUBLISHING.md)), which takes the downloaded `.ipa` from here.

### Simulator builds

`BuildRequest { action: Some("build"), .. }` builds for `generic/platform=iOS Simulator`. Its `.app` comes back as an `app_zip` artifact whose `app_path` is the unzipped bundle on the host. You can pass that path to `MacHostBackend::install_host_path` (or `HostClient::install_app`) without downloading anything.

## 3. Incremental upload

- **Manifest first.** The client sends `{path, size, sha256}` for every file. The host answers with the paths that are missing or different. With `delete_stale` (the default) it also deletes host files that no longer exist locally. Host hashes are cached by (size, mtime), so a repeat release of an unchanged tree uploads **nothing**; the mock test checks exactly this.
- **Batches.** The missing files are packed into plain ustar archives (pax `path` records for long or non-ASCII names). Each archive stays below the host's `max_upload_bytes`, which defaults to 64 MiB (`--max-upload-bytes`). A single file larger than that fails with a clear error; raise the flag on the host.
- **Warm builds.** Reusing `workspace_id` also keeps `DerivedData`, so xcodebuild rebuilds only what changed. Uploaded files get the host's current time as mtime, so changed files are newer than their build products.
- **Excluded by default:** `.git`, `.hg`, `.svn`, `.build`, `build`, `DerivedData`, `xcuserdata`, `.DS_Store`, `.macbox` and `*.xcuserstate`. Set `ReleaseOptions::excludes` to change this.
- **Symlinks.** The host accepts **no symlinks**. The client therefore dereferences (copies) symlinks whose target is inside the project, such as CocoaPods' header links. It refuses symlinks that point outside the project, so a link like `key -> ~/.ssh/id_rsa` can never leak a file. Symlink loops are detected.
- **Why plain tar, not tar.zst?** The daemon has zero third-party dependencies and decompressing zstd would need one. The macOS `bsdtar` on the build machine reports `bsdtar 3.5.3 - libarchive 3.7.4 zlib/1.2.12 liblzma/5.4.3 bz2lib/1.0.8`, with no zstd, so shelling out to it would not help either. Whether any Apple framework decodes zstd was not checked. Over an SSH tunnel, enable compression there (`ssh -C`).
- **Shared schemes (unverified caveat).** `xcuserdata` is excluded, and as far as we know Xcode keeps non-shared (per-user) schemes there. If `xcodebuild` on the host cannot find your scheme, mark it *Shared* in Xcode (Manage Schemes), which moves it to `xcshareddata`, or remove `xcuserdata` from `excludes`.

## 4. Security

- **The token grants code execution on the Mac.** Building runs the project's Run Script phases, Swift package plugins and macros as the daemon's user. Typed, validated build arguments cannot change that: the project *is* code. So:
  - run `macbox-host` as a **dedicated user on a dedicated Mac** (an EC2 Mac per tenant, or your own spare machine);
  - put nothing in that user's keychain except the signing identity it needs;
  - treat the token like an SSH key to that account.
- **No raw xcodebuild arguments.** Every value is a typed field:
  - strings may not start with `-` or contain control characters;
  - build-setting names must match `[A-Z_][A-Z0-9_]*`;
  - `team_id` must be 10 characters;
  - project paths must be real directories inside the workspace (no symlinks);
  - the API key must be an existing `.p8` already on the host.
- **Uploads cannot escape the workspace.** Before anything is written, the whole archive is validated: no symlinks, hard links or devices; no absolute paths, `..`, NUL or backslashes; checksums verified; entry and size caps. While writing, every parent directory is `lstat`-checked, so nothing is written through a symlink that a build left behind. Files land via `O_NOFOLLOW|O_EXCL` temp files and `rename`. The Swift tests cover each of these rules.
- **Transport.** The host has no TLS. Use an SSH tunnel, a TLS proxy or a private network. The client always sends a Bearer token and never sends `Origin` or `Sec-Fetch-Site`; the host refuses requests that carry them.
- **Integrity.** Artifacts carry a SHA-256 that the host computes after the build, and the client refuses a download that does not match.
- **Resource limits.** Upload size and time limits; one concurrent build by default (`--max-concurrent-builds`); 32 workspaces (`--max-workspaces`); build logs capped at 64 MiB; whole-job timeout of 60 s to 4 h. Only the latest job's outputs are kept per workspace. Delete workspaces with `DELETE /v1/workspaces/:id`.
- **Secrets in logs.** The job log contains xcodebuild's full output and the generated `ExportOptions.plist`. Do not put secrets in build settings.

## 5. Known gaps

- Real `xcodebuild` runs have not been verified (see the note at the top).
- There is no upload to App Store Connect from the host. `destination: upload` in exportOptions is deliberately not exposed; use `macbox-publish`.
- Jobs live in memory: a host restart forgets running and finished jobs. Workspaces and the latest artifacts persist.
- An empty directory is not uploaded, because only files are synced.
- `MacHostBackend::install` dereferences symlinks inside a local `.app`. That is fine for typical iOS simulator apps, but wrong for bundles that rely on symlinked framework layouts (macOS-style `Versions/Current`).

## Sources

- [1] Apple Developer Forums, "Cannot sign app with xcodebuild and authenticationKey": https://developer.apple.com/forums/thread/690676
- [2] Apple Developer Forums, "Correct settings to setup Xcode/xcodebuild in a CI using automatically managed signing (Xcode 16)": https://developer.apple.com/forums/thread/764554
- [3] Apple Developer Forums, "Cloud Signing via Developer ID doesn't seem to work with Admin API Keys": https://developer.apple.com/forums/thread/776036
- [4] Apple Developer Forums, "xcodebuild distribution documentation": https://developer.apple.com/forums/thread/731625
- [5] bitrise-io/go-xcode `exportoptions` package docs (method constants deprecated since Xcode 15.3): https://pkg.go.dev/github.com/bitrise-io/go-xcode/exportoptions
- [6] Bitrise discussion, "Command line name 'ad-hoc' is deprecated. Use 'release-testing' instead" (Xcode 15.4): https://discuss.bitrise.io/t/error-on-archive-with-xcode-15-4-command-line-name-ad-hoc-is-deprecated-use-release-testing-instead/24406
- [7] AWS, "Amazon EC2 Mac instances" (Considerations): https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/ec2-mac-instances.html
- Local observations (2026-12-10, build machine): `xcrun --find xcodebuild` → exit 72 with the Command Line Tools only; `tar --version` → `bsdtar 3.5.3 - libarchive 3.7.4 zlib/1.2.12 liblzma/5.4.3 bz2lib/1.0.8`.
