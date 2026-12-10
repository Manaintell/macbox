# rcodesign

indygreg/apple-platform-rs contains the apple-codesign crate (v0.29.0, MPL-2.0, rust-version 1.92.0), which builds the `rcodesign` binary. It is a pure-Rust replacement for Apple's codesign, notarytool and stapler that runs on Linux. `rcodesign sign` signs Mach-O files, .app bundles, DMGs and XAR/pkg files. If you give it no certificate it does ad-hoc signing: digests only, no CMS signature. `notary-submit` (alias `notarize`) uploads bundles, zip, xar and dmg files to Apple's Notary API, can wait for the result and staple the ticket. `staple` writes tickets into bundles, DMGs and XARs, but not bare Mach-O. `verify` only accepts Mach-O and the code itself warns that it is buggy. All flag names below were checked against the clap derive code in apple-codesign/src/cli/mod.rs and apple-codesign/src/cli/certificate_source.rs.

## Facts

- **crate/binary**: Crate name `apple-codesign`, version 0.29.0, edition 2021, rust-version 1.92.0. Its [[bin]] is `rcodesign` at src/main.rs. Default feature is `notarize` (pulls in app-store-connect, aws-config, aws-sdk-s3, aws-smithy-http, aws-smithy-types). Optional features: `smartcard` (yubikey) and `pkcs11` (cryptoki).  
  _source: indygreg_apple-platform-rs/apple-codesign/Cargo.toml:2-16,124-135_
- **crate deps weight**: Heavy non-optional dependencies include reqwest 0.12 (blocking, http2, json, rustls-tls-native-roots), tokio 1.52 (rt), tungstenite 0.28 (rustls), clap 4.6, figment, dialoguer, rayon, ring, rsa, p256, goblin, object, x509-certificate 0.25, cryptographic-message-syntax 0.28, plist, zip 7.2 and minicbor. Path-only workspace crates: app-store-connect 0.7.0, apple-bundles 0.21.0, apple-flat-package 0.20.0 and apple-xar 0.20.0. On macOS it also adds security-framework; on Windows, windows-sys.  
  _source: indygreg_apple-platform-rs/apple-codesign/Cargo.toml:18-110_
- **install**: Docs give these install commands: `cargo install apple-codesign`, `cargo install --features smartcard apple-codesign`, `cargo install --git https://github.com/indygreg/apple-platform-rs --branch main rcodesign`.  
  _source: indygreg_apple-platform-rs/apple-codesign/docs/apple_codesign_getting_started.rst:26-55_
- **global flags**: Global flags: `-C/--config-file <PATH>` (repeatable; the special value `/dev/null` skips loading the default config files), `-P/--profile <NAME>`, and `-v/--verbose` (count: 0=Warn, 1=Info, 2=Debug, 3+=Trace). When there is no -C, rcodesign merges $XDG_CONFIG/rcodesign/rcodesign.toml and $(pwd)/rcodesign.toml. Environment variables prefixed `RCODESIGN_` override everything.  
  _source: indygreg_apple-platform-rs/apple-codesign/src/cli/mod.rs:2433-2489; apple-codesign/src/cli/config.rs:85-118_
- **sign positional args**: `rcodesign sign [OPTIONS] <INPUT_PATH> [OUTPUT_PATH]`. `input_path: PathBuf` is required and `output_path: Option<PathBuf>` is optional. With an output path it calls `UnifiedSigner::sign_path(input, output)`; without one it signs in place via `sign_path_in_place(input)`.  
  _source: indygreg_apple-platform-rs/apple-codesign/src/cli/mod.rs:1501-1505,1570-1583_
- **sign input types**: `sign` accepts a single or fat Mach-O, a bundle directory (signed recursively, including nested bundles and Mach-O), a DMG, or a XAR (.pkg).  
  _source: indygreg_apple-platform-rs/apple-codesign/src/cli/mod.rs:2138-2154_
- **sign ad-hoc default**: With no certificate source, the signature holds only digests: ad-hoc signing (the doc comment says 'This is often referred to as "ad-hoc" signing'). In code, `resolve_certificates` returns an empty set when no source is given; P12SigningKey with no path returns `Default::default()`. The timestamp URL is only applied when `settings.signing_key().is_some()`, so ad-hoc signing makes no network call to the timestamp server.  
  _source: indygreg_apple-platform-rs/apple-codesign/src/cli/mod.rs:2255-2259,1535-1543; apple-codesign/src/cli/certificate_source.rs:389-405,702-720_
- **sign p12 flags**: `--p12-file <PATH>` (alias `--pfx-file`). `--p12-password <SECRET>` (alias `--pfx-password`). `--p12-password-file <PATH>` (alias `--pfx-password-file`). The two password flags are in the same clap group "p12-password". The password file is read and only its first line is used; an empty file is an error.  
  _source: indygreg_apple-platform-rs/apple-codesign/src/cli/certificate_source.rs:363-385; apple-codesign/src/cli/mod.rs:96-114_
- **sign p12 password prompt (gotcha)**: If --p12-file is given without --p12-password or --p12-password-file, `get_pkcs12_password` falls back to `dialoguer::Password::new().with_prompt("Please enter password for p12 file").interact()`, an interactive TTY prompt. A non-interactive caller must always pass one of the password flags.  
  _source: indygreg_apple-platform-rs/apple-codesign/src/cli/mod.rs:96-114_
- **sign other cert sources**: Other certificate sources: `--pem-file <PATH>` (alias `--pem-source`), `--certificate-der-file` (aliases `--der-source`, `--der-file`), `--keychain-domain` and `--keychain-fingerprint` (macOS only), `--windows-store-name` and `--windows-store-sha1-fingerprint`, `--smartcard-slot`, `--smartcard-pin`, `--smartcard-pin-env`, `--remote-signing-url`, `--remote-public-key`, `--remote-public-key-pem-file`, `--remote-shared-secret`, `--remote-shared-secret-env`, and `--pkcs11-*` flags.  
  _source: indygreg_apple-platform-rs/apple-codesign/src/cli/certificate_source.rs:141-155,213-225,289-299,410-414,455-491,585-594,724-760_
- **sign entitlements**: `-e` / `--entitlements-xml-file <PATH>` (alias `--entitlements-xml-path`). Repeatable `Vec<String>`; the value must be a plist XML file. It is a scoped setting.  
  _source: indygreg_apple-platform-rs/apple-codesign/src/cli/mod.rs:1117-1124_
- **sign code-signature-flags**: `--code-signature-flags <VALUE>` (repeatable). Valid values: host, hard, kill, expires, library, runtime, linker-signed. So `--code-signature-flags runtime` enables the hardened runtime. It is a scoped setting.  
  _source: indygreg_apple-platform-rs/apple-codesign/src/cli/mod.rs:1086-1090_
- **sign other scoped flags**: Other scoped flags: `--binary-identifier <IDENTIFIER>`; `--code-requirements-file <PATH>` (alias `--code-requirements-path`; binary/compiled requirements only, the DSL is not parsed); `--code-resources-file <PATH>` (alias `--code-resources`); `--digest <none|sha1|sha256|sha384|sha512>`; `--launch-constraints-self-file`; `--launch-constraints-parent-file`; `--launch-constraints-responsible-file`; `--library-constraints-file`; `--runtime-version <VERSION>`; `--info-plist-file <PATH>` (alias `--info-plist-path`).  
  _source: indygreg_apple-platform-rs/apple-codesign/src/cli/mod.rs:1065-1162_
- **sign scoped value syntax (gotcha)**: A scoped value is `<value>` or `<scope>:<value>`. `split_scoped_value` uses `s.splitn(2, ':')`, so the first colon always separates scope from value. A value with no colon gets scope `@main`. Any path containing ':' will be mis-parsed, so avoid colons in temp paths or add an explicit scope (e.g. `@main:/path`). The documented scopes are `main`, `@<int>`, `@[cpu_type=..]`, `<relpath>`, `<relpath>@<int>` and `<relpath>@[cpu_type=..]`.  
  _source: indygreg_apple-platform-rs/apple-codesign/src/cli/mod.rs:1193-1203,2172-2201_
- **sign global flags**: Non-scoped sign flags: `--team-name <NAME>`; `--signing-time <RFC3339>`; `--timestamp-url <URL>` (default APPLE_TIMESTAMP_URL; the special value `none` disables timestamping); `--exclude <GLOB>` (repeatable; `--exclude '**'` gives codesign's non-deep behaviour); `--shallow`; `--for-notarization` (requires a Developer ID cert and a timestamp server, and adds the runtime flag to all Mach-O).  
  _source: indygreg_apple-platform-rs/apple-codesign/src/cli/mod.rs:1429-1499,2357-2358_
- **sign team id**: The team ID is set automatically from the signing certificate when one is present; `--team-name` overrides it.  
  _source: indygreg_apple-platform-rs/apple-codesign/src/cli/mod.rs:1553-1562_
- **sign bundle overrides**: When signing a bundle, these flags are ignored: --binary-identifier for the main executable (CFBundleIdentifier from Info.plist is used), --code-resources-path (computed), --info-plist-path, and --digest.  
  _source: indygreg_apple-platform-rs/apple-codesign/src/cli/mod.rs:2224-2234_
- **notary api auth flags**: The NotaryApi flattened args are `--api-key-file <PATH>` (alias `--api-key-path`, clap group "source"), `--api-issuer <ID>` (requires api_key) and `--api-key <KEYID>` (requires api_issuer). The key file is tried first, then issuer+key. If neither is given the error is NotarizeNoAuthCredentials. With issuer+key, the file `AuthKey_<ID>.p8` is searched in $(pwd)/private_keys/, ~/private_keys/, ~/.private_keys/ and ~/.appstoreconnect/private_keys/.  
  _source: indygreg_apple-platform-rs/apple-codesign/src/cli/mod.rs:116-147,2081-2087_
- **notary-submit flags**: `rcodesign notary-submit [--wait] [--max-wait-seconds <u64, default 600>] [--staple] <PATH> [api auth flags]`; subcommand alias `notarize`. `--staple` implies `--wait` (`let wait = self.wait || self.staple`). After a successful wait, `--staple` calls `Stapler::new()?.staple_path(path)`.  
  _source: indygreg_apple-platform-rs/apple-codesign/src/cli/mod.rs:821-873,2104-2107_
- **notary-submit supported inputs**: `Notarizer::notarize_path` accepts Bundle, Xar, Zip and Dmg. MachO and Other return NotarizeUnsupportedPath.  
  _source: indygreg_apple-platform-rs/apple-codesign/src/notarization.rs:179-196_
- **notary-wait / notary-log**: `rcodesign notary-wait [--max-wait-seconds <default 600>] <SUBMISSION_ID> [api auth flags]`. NotaryLog and NotaryList also flatten NotaryApi.  
  _source: indygreg_apple-platform-rs/apple-codesign/src/cli/mod.rs:767-805,875-898_
- **encode-app-store-connect-api-key**: `rcodesign encode-app-store-connect-api-key [-o/--output-path <PATH>] <ISSUER_ID> <KEY_ID> <PRIVATE_KEY_PATH>`. All three are positional; PRIVATE_KEY_PATH is the .p8 PEM. Without -o, the JSON goes to stdout. With -o, it writes the file and tries to make its permissions private. Docs example: `rcodesign encode-app-store-connect-api-key -o ~/.appstoreconnect/key.json ...`.  
  _source: indygreg_apple-platform-rs/apple-codesign/src/cli/mod.rs:414-451,1980-2003; apple-codesign/docs/apple_codesign_getting_started.rst:114-121_
- **api key JSON shape**: UnifiedApiKey derives Serialize/Deserialize with no rename attributes, so the JSON is `{"issuer_id": "<uuid>", "key_id": "<KEYID>", "private_key": "<base64 DER of ECDSA private key>"}`. It is written with serde_json::to_string_pretty.  
  _source: indygreg_apple-platform-rs/app-store-connect/src/api_key.rs:34-48,79,91_
- **staple**: `rcodesign staple <PATH>`. It changes the file in place. Supported: Dmg, Bundle and Xar. MachO, Zip and Other return StapleUnsupportedPath, so you cannot staple a .zip or a bare binary.  
  _source: indygreg_apple-platform-rs/apple-codesign/src/cli/mod.rs:1774-1786; apple-codesign/src/stapling.rs:300-330_
- **verify**: `rcodesign verify <PATH>`. It only works on Mach-O; any other path type returns CliGeneralError. It warns that it 'is known to be buggy and gives misleading results'. Problems are printed to stdout, one per line. With no problems it exits 0 and prints 'no problems detected!' to stderr; otherwise it returns the VerificationProblems error (non-zero exit).  
  _source: indygreg_apple-platform-rs/apple-codesign/src/cli/mod.rs:1789-1822_
- **inspection alternative**: `rcodesign print-signature-info` (struct PrintSignatureInfo) and `rcodesign extract <COMMAND> <INPUT_PATH>` exist for inspecting signatures. They are a better choice than `verify` for checking what was signed.  
  _source: indygreg_apple-platform-rs/apple-codesign/src/cli/mod.rs:934,2009-2010_
- **library API**: Public library API: `UnifiedSigner::new(settings: SigningSettings)`, `.sign_path(input, output)`, `.sign_path_in_place(path)`. SigningSettings has set_signing_key, set_entitlements_xml, set_code_signature_flags/add_code_signature_flags, set_team_id, chain_apple_certificates and set_time_stamp_url. Also `notarization::Notarizer::{from_api_key_file, from_api_key_id, notarize_path}` and `stapling::Stapler::{new, staple_path}`. The crate's lib also exports `pub mod cli`.  
  _source: indygreg_apple-platform-rs/apple-codesign/src/signing.rs:28-53; apple-codesign/src/signing_settings.rs:339,357,464,609,717,725; apple-codesign/src/notarization.rs:156-196; apple-codesign/src/stapling.rs:300; apple-codesign/src/lib.rs:113-172_
- **logging**: The default log level is Warn, and rcodesign writes progress messages such as 'signing X to Y' at warn level to stderr through env_logger. `RUST_LOG` is also honoured (parse_default_env).  
  _source: indygreg_apple-platform-rs/apple-codesign/src/cli/mod.rs:2491-2516,1571-1582_

## Unknowns

- Whether the bundle signer automatically embeds a provisioning profile (embedded.mobileprovision) or applies iOS-specific defaults when an iOS .app is ad-hoc signed. I did not read bundle_signing.rs in depth. The sign docs only mention 'macOS flavored vs iOS flavored bundles' as a quirk (docs/apple_codesign_quirks.rst:18).
- Whether ad-hoc-signed iOS apps run on vphone-linux (that depends on the emulator, not rcodesign).
- The exact Notary API HTTP routes and JSON, and the status values printed by --wait. These live in app-store-connect/src/notary_api.rs and notarization.rs wait loop, which I did not read.
- The exact value of APPLE_TIMESTAMP_URL. I did not open the constant definition.
- Whether `--p12-password ""` (an empty string) is accepted by clap and parse_pfx_data for password-less p12 files. Not tested.
- Exit codes beyond 'non-zero on Err'. I did not read main.rs error-to-exit-code mapping.

## Recommendation

Shell out to the `rcodesign` binary rather than linking the `apple-codesign` crate. Linking it would pull in reqwest, tokio, tungstenite, the aws-sdk-s3 stack (through the default `notarize` feature), rustls, ring, rsa, p256, goblin, object, rayon, clap, figment and dialoguer. That is a heavy compile, and it needs rust-version 1.92. It would also tie macbox to MPL-2.0 internals and to the workspace path crates. The CLI is stable, needs no interactive input as long as you always pass a p12 password, and can be installed with `cargo install apple-codesign`.

If you later want an in-process path, depend on `apple-codesign = { version = \"0.29\", default-features = false }` for signing only (this drops notarization and the aws/app-store-connect deps). Then call `SigningSettings::default()` and `UnifiedSigner::new(settings).sign_path(in, out)`.

Suggested Rust wrapper (std::process::Command, separate args, no shell):

```rust
pub struct SignOpts {
    pub p12: Option<(PathBuf, P12Pass)>,          // None => ad-hoc
    pub entitlements: Option<PathBuf>,
    pub hardened_runtime: bool,
    pub team_name: Option<String>,
    pub timestamp: Option<String>,                // Some("none") to disable
    pub for_notarization: bool,
}
pub enum P12Pass { Literal(String), File(PathBuf) }

pub fn rcodesign_sign(input: &Path, output: Option<&Path>, o: &SignOpts) -> Result<Output>
pub fn rcodesign_encode_api_key(issuer: &str, key_id: &str, p8: &Path, out: &Path) -> Result<()>
pub fn rcodesign_notary_submit(path: &Path, api_key_json: &Path, wait: bool, staple: bool, max_wait_secs: u64) -> Result<Output>
pub fn rcodesign_staple(path: &Path) -> Result<()>
pub fn rcodesign_print_info(path: &Path) -> Result<String>
```

How each wrapper builds its arguments:
- **Base args:** always start with `-C /dev/null`, so stray `rcodesign.toml` files in the user's config or the working directory are not loaded.
- **Sign:** `sign`, then `--p12-file P` plus either `--p12-password S` or `--p12-password-file F` (always one of them, or rcodesign blocks on a TTY prompt). Add `-e @main:<abs path>` for entitlements and `--code-signature-flags runtime` for hardened runtime. Prefix scoped values with an explicit scope (`@main:<value>`), because rcodesign splits on the first ':'. Optionally add `--team-name`, `--timestamp-url none` and `--for-notarization`. Put `<input> [output]` last. Prefer the password-file form so the secret is not visible in `ps`.
- **Notary submit:** `notary-submit --api-key-file <json> [--wait] [--staple] --max-wait-seconds N <path>`. `--staple` implies `--wait`. Only .app bundles, .zip, .pkg/xar and .dmg are accepted.
- **Staple:** `staple <path>`. Only bundles, DMGs and XARs work, not a zip or a bare binary.

Parse stdout and stderr only as human-readable text, keyed on the exit status. Don't rely on `verify` (Mach-O only and self-described as buggy); use `print-signature-info` to inspect instead.

For iOS simulator or vphone ad-hoc builds: running `sign` with no certificate flags gives an ad-hoc signature with no network access. Pass `-e` with entitlements that include `get-task-allow` if you need it.
