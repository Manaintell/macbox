#!/usr/bin/env bash
# verify-publish-with-rea.sh - cross-check an App Store .ipa (or a signed .app) with rea,
# independently of macbox-publish's own preflight.
#
#   scripts/verify-publish-with-rea.sh <App.ipa | App.app> [--out DIR] [--keep]
#
# It runs these rea commands (https://www.npmjs.com/package/rea-agents) and then checks the
# results against what App Store Connect is known to require:
#
#   inspect-plist          Info.plist of the app and of each .appex, the decoded
#                          embedded.mobileprovision, PrivacyInfo.xcprivacy
#   inspect-asset-catalog  Assets.car (AppIcon renditions, catalog platform)
#   inspect-macho          every Mach-O in the bundle (LC_BUILD_VERSION platform, SDK, minOS,
#                          encryption, dylib paths)
#   list-architectures     every Mach-O (arm64 only; no x86_64, arm64e, armv7 or fat slices)
#   inspect-signature      every Mach-O (signer, team ID, entitlements, designated requirement)
#
# `rea inspect-binary-layout` is not used: rea 6.7 supports only Linux x86-64 ELF there.
#
# What it does NOT prove: rea wraps Apple's own tools on this Mac (plutil, assetutil, codesign,
# lipo, otool), so it is independent of macbox-publish's parsers but not of Apple's tools.
# A clean run does not guarantee that App Store Connect accepts the build.
#
# Requirements: macOS (rea's native providers call codesign, assetutil, plutil and lipo),
# Node.js with npx, python3, unzip. Set REA="path/to/rea" to use an installed rea instead of
# `npx -y rea-agents`.
#
# Exit codes: 0 = no FAIL findings, 1 = at least one FAIL, 2 = usage or environment error.
# Report files (raw rea JSON + report.json + report.txt) are written to --out DIR when given.

set -euo pipefail

usage() {
    sed -n '2,30p' "$0" | sed 's/^# \{0,1\}//'
    exit 2
}

input=""
out_dir=""
keep=0
while [ $# -gt 0 ]; do
    case "$1" in
        --out) out_dir="${2:?--out needs a directory}"; shift 2 ;;
        --keep) keep=1; shift ;;
        -h|--help) usage ;;
        -*) echo "unknown option: $1" >&2; exit 2 ;;
        *) [ -z "$input" ] || { echo "only one input path" >&2; exit 2; }; input="$1"; shift ;;
    esac
done
[ -n "$input" ] || usage
[ -e "$input" ] || { echo "no such file: $input" >&2; exit 2; }

if [ "$(uname -s)" != "Darwin" ]; then
    echo "error: needs macOS (rea's Apple providers wrap codesign, assetutil, plutil, lipo)" >&2
    exit 2
fi
for tool in python3 unzip; do
    command -v "$tool" >/dev/null || { echo "error: $tool not found" >&2; exit 2; }
done
if [ -n "${REA:-}" ]; then
    read -r -a REA_CMD <<<"$REA"
else
    command -v npx >/dev/null || { echo "error: npx not found (install Node.js) or set REA" >&2; exit 2; }
    REA_CMD=(npx -y rea-agents)
fi

work="$(mktemp -d "${TMPDIR:-/tmp}/verify-rea.XXXXXX")"
cleanup() { if [ "$keep" = 1 ]; then echo "kept work dir: $work" >&2; else rm -rf "$work"; fi; }
trap cleanup EXIT
raw="$work/rea"
mkdir -p "$raw"

# Resolve the .app.
ipa=""
case "$input" in
    *.ipa|*.IPA)
        ipa="$(cd "$(dirname "$input")" && pwd)/$(basename "$input")"
        unzip -q "$ipa" -d "$work/x"
        app="$(find "$work/x/Payload" -maxdepth 1 -name '*.app' -type d | head -n 1)"
        [ -n "$app" ] || { echo "error: no Payload/*.app in $input" >&2; exit 1; }
        ;;
    *.app|*.app/)
        app="$(cd "$input" && pwd)"
        ;;
    *) echo "error: input must be an .ipa or .app" >&2; exit 2 ;;
esac

# rea <name> <args...>: JSON on stdout to $raw/<name>.json, stderr to $raw/<name>.err.
rea() {
    local name="$1"; shift
    "${REA_CMD[@]}" "$@" --format json >"$raw/$name.json" 2>"$raw/$name.err" || true
}

echo "rea: $("${REA_CMD[@]}" --version 2>/dev/null | tail -n 1)" >&2
echo "inspecting $app" >&2

rea app-plist inspect-plist "$app"
rea app-catalog inspect-asset-catalog "$app"
rea app-signature inspect-signature "$app"
if [ -f "$app/PrivacyInfo.xcprivacy" ]; then
    rea app-privacy inspect-plist "$app" --relative-path PrivacyInfo.xcprivacy
fi

# Decode embedded.mobileprovision (CMS) to a plain plist, then read it through rea.
if [ -f "$app/embedded.mobileprovision" ]; then
    prof="$work/profile.plist"
    if ! security cms -D -i "$app/embedded.mobileprovision" >"$prof" 2>/dev/null || [ ! -s "$prof" ]; then
        # Not a CMS blob security(1) can parse: take the embedded XML plist as is.
        python3 -I - "$app/embedded.mobileprovision" "$prof" <<'PY'
import sys
b = open(sys.argv[1], "rb").read()
s, e = b.find(b"<?xml"), b.find(b"</plist>")
open(sys.argv[2], "wb").write(b[s:e + 8] if s >= 0 and e > s else b"")
PY
    fi
    [ -s "$prof" ] && rea profile inspect-plist "$app" --relative-path "$prof"
fi

# Nested bundles' Info.plist.
idx=0
while IFS= read -r -d '' appex; do
    rel="${appex#"$app"/}"
    rea "appex-plist-$idx" inspect-plist "$app" --relative-path "$rel/Info.plist"
    printf '%s\n' "$rel" >"$raw/appex-plist-$idx.path"
    idx=$((idx + 1))
done < <(find "$app" -name '*.appex' -type d -print0)

# Every Mach-O file in the bundle (by magic number, not by name).
python3 -I - "$app" >"$work/machos.txt" <<'PY'
import os, sys
magics = {b"\xcf\xfa\xed\xfe", b"\xce\xfa\xed\xfe", b"\xca\xfe\xba\xbe", b"\xca\xfe\xba\xbf",
          b"\xfe\xed\xfa\xcf", b"\xfe\xed\xfa\xce"}
root = sys.argv[1]
for d, _, files in os.walk(root):
    for f in files:
        p = os.path.join(d, f)
        if os.path.islink(p):
            continue
        try:
            with open(p, "rb") as fh:
                head = fh.read(8)
        except OSError:
            continue
        # 0xcafebabe is also Java class magic; Mach-O fat has a small arch count next.
        if head[:4] in magics and not (head[:4] == b"\xca\xfe\xba\xbe" and int.from_bytes(head[4:8], "big") > 30):
            print(os.path.relpath(p, root))
PY
idx=0
while IFS= read -r rel; do
    [ -n "$rel" ] || continue
    printf '%s\n' "$rel" >"$raw/macho-$idx.path"
    rea "macho-$idx" inspect-macho "$app/$rel"
    rea "archs-$idx" list-architectures "$app/$rel"
    rea "sig-$idx" inspect-signature "$app/$rel"
    idx=$((idx + 1))
done <"$work/machos.txt"

# Evaluate.
set +e
python3 -I - "$raw" "$app" "${ipa:-}" <<'PY'
import glob, json, os, re, sys, zipfile, datetime

raw, app, ipa = sys.argv[1], sys.argv[2], sys.argv[3]
findings = []

def add(level, area, check, detail):
    findings.append({"level": level, "area": area, "check": check, "detail": detail})

def load(name):
    p = os.path.join(raw, name + ".json")
    try:
        d = json.load(open(p))
    except Exception as e:
        return None, f"no JSON from rea ({e}); see {name}.err"
    if not isinstance(d, dict) or "normalized_result" not in d or d["normalized_result"] is None:
        msg = d.get("message") if isinstance(d, dict) else None
        return None, f"rea error: {msg or str(d)[:200]}"
    return d["normalized_result"], None

def ver(s):
    try:
        return tuple(int(x) for x in str(s).split("."))
    except ValueError:
        return None

# ---- Info.plist
info, err = load("app-plist")
if info is None:
    add("FAIL", "Info.plist", "readable", err)
    info = {}
else:
    info = info.get("value") or {}
for k in ["CFBundleIdentifier", "CFBundleExecutable", "CFBundleShortVersionString",
          "CFBundleVersion", "MinimumOSVersion", "CFBundlePackageType"]:
    if k not in info:
        add("FAIL", "Info.plist", k, "missing")
if "MacboxTestBuild" in info:
    add("FAIL", "Info.plist", "MacboxTestBuild", "test-build marker present; never upload this")
mos = ver(info.get("MinimumOSVersion", ""))
if mos and mos[0] < 13:
    add("FAIL", "Info.plist", "MinimumOSVersion", f"{info.get('MinimumOSVersion')} < 13 (required since 2026-09-09)")
if info.get("CFBundleSupportedPlatforms") not in (None, ["iPhoneOS"]):
    add("FAIL", "Info.plist", "CFBundleSupportedPlatforms", f"{info.get('CFBundleSupportedPlatforms')} (expected ['iPhoneOS'])")
if info.get("DTPlatformName") != "iphoneos":
    add("FAIL", "Info.plist", "DTPlatformName", f"{info.get('DTPlatformName')!r} (expected 'iphoneos')")
sdk = str(info.get("DTSDKName", ""))
m = re.fullmatch(r"iphoneos(\d+)(\.\d+)*", sdk)
if not m:
    add("FAIL", "Info.plist", "DTSDKName", f"{sdk!r} is not an iphoneos SDK name")
elif int(m.group(1)) < 26:
    add("FAIL", "Info.plist", "DTSDKName", f"{sdk} < iOS 26 SDK (required since 2026-04-28)")
try:
    if int(info.get("DTXcode", "0")) < 2600:
        add("FAIL", "Info.plist", "DTXcode", f"{info.get('DTXcode')!r} < 2600 (Xcode 26 required)")
except ValueError:
    add("FAIL", "Info.plist", "DTXcode", f"{info.get('DTXcode')!r} is not numeric")
for k in ["DTXcodeBuild", "DTSDKBuild", "DTPlatformVersion", "DTPlatformBuild", "DTCompiler"]:
    if not info.get(k):
        add("WARN", "Info.plist", k, "missing or empty (Xcode always writes it)")
if info.get("DTPlatformVersion") and sdk.startswith("iphoneos") and sdk[8:] != info.get("DTPlatformVersion"):
    add("WARN", "Info.plist", "DTPlatformVersion", f"{info.get('DTPlatformVersion')} differs from DTSDKName {sdk}")
if "BuildMachineOSBuild" not in info:
    add("INFO", "Info.plist", "BuildMachineOSBuild", "absent (Xcode writes it; acceptance without it is unverified)")
if "ITSAppUsesNonExemptEncryption" not in info:
    add("INFO", "Info.plist", "ITSAppUsesNonExemptEncryption", "absent: App Store Connect will ask the export-compliance question")
if "UILaunchScreen" not in info and "UILaunchStoryboardName" not in info:
    add("FAIL", "Info.plist", "launch screen", "neither UILaunchScreen nor UILaunchStoryboardName (ITMS-90475/90476 class)")
caps = info.get("UIRequiredDeviceCapabilities")
if isinstance(caps, list) and caps and "arm64" not in caps:
    add("WARN", "Info.plist", "UIRequiredDeviceCapabilities", f"{caps} has no arm64")
icon_name = info.get("CFBundleIconName")
if not icon_name:
    add("FAIL", "Info.plist", "CFBundleIconName", "missing (ITMS-90713: required with an asset-catalog icon)")

# ---- Assets.car
cat, err = load("app-catalog")
if cat is None:
    add("FAIL", "Assets.car", "readable", err)
else:
    recs = cat.get("records") or []
    if not cat.get("catalogs"):
        add("FAIL", "Assets.car", "present", "no Assets.car in the bundle (ITMS-90022/90704 class)")
    hdrs = [r["metadata"] for r in recs if r.get("kind") == "catalog"]
    for h in hdrs:
        if h.get("Platform") != "ios":
            add("FAIL", "Assets.car", "Platform", f"{h.get('Platform')!r} (expected 'ios' for a device build)")
        tool = str(h.get("AssetStorageVersion", ""))
        if not tool.startswith("Xcode"):
            add("INFO", "Assets.car", "AssetStorageVersion", f"{tool!r}: not written by Xcode's actool")
    icons = [r["metadata"] for r in recs if r.get("kind") == "rendition"
             and r["metadata"].get("Name") == icon_name and r["metadata"].get("AssetType") == "Icon Image"]
    if icon_name and not icons:
        add("FAIL", "Assets.car", "AppIcon", f"no 'Icon Image' renditions named {icon_name!r}")
    if icons and not any(i.get("PixelWidth") == 1024 and i.get("PixelHeight") == 1024 for i in icons):
        add("FAIL", "Assets.car", "1024 icon", "no 1024x1024 App Store icon rendition (ITMS-90704)")
    if icon_name and not any(r["metadata"].get("AssetType") == "MultiSized Image" and r["metadata"].get("Name") == icon_name for r in recs):
        add("WARN", "Assets.car", "MultiSized Image", f"no MultiSized Image record for {icon_name!r} (actool writes one)")
    idioms = sorted({i.get("Idiom") for i in icons})
    fam = info.get("UIDeviceFamily") or []
    if 2 in fam and icons and not ({"pad", "universal"} & set(idioms)):
        add("FAIL", "Assets.car", "iPad icon", f"UIDeviceFamily has 2 but icon idioms are {idioms} (ITMS-90023 class)")
    if icons:
        add("INFO", "Assets.car", "AppIcon renditions", f"idioms={idioms}, sizes={sorted({(i.get('PixelWidth'), i.get('Scale')) for i in icons})}")

# ---- Provisioning profile
prof, err = load("profile")
if prof is None:
    add("FAIL", "profile", "embedded.mobileprovision", err if os.path.exists(os.path.join(raw, "profile.json")) else "missing")
    prof = {}
else:
    prof = prof.get("value") or {}
    if prof.get("ProvisionedDevices"):
        add("FAIL", "profile", "kind", "lists ProvisionedDevices: development or ad hoc profile, not App Store")
    if prof.get("ProvisionsAllDevices"):
        add("FAIL", "profile", "kind", "ProvisionsAllDevices: enterprise profile")
    pe = prof.get("Entitlements") or {}
    if pe.get("get-task-allow") is True:
        add("FAIL", "profile", "get-task-allow", "true: development profile")
    exp = prof.get("ExpirationDate")
    if isinstance(exp, dict):  # rea encodes plist dates as {"$plist_type": "date", "iso8601": ...}
        exp = exp.get("iso8601")
    if exp:
        try:
            t = datetime.datetime.fromisoformat(str(exp).replace("Z", "+00:00"))
            if t < datetime.datetime.now(datetime.timezone.utc):
                add("FAIL", "profile", "ExpirationDate", f"expired {exp}")
        except ValueError:
            add("WARN", "profile", "ExpirationDate", f"unparsed {exp!r}")
prof_team = (prof.get("TeamIdentifier") or [None])[0]
prof_prefix = (prof.get("ApplicationIdentifierPrefix") or [prof_team])[0]
prof_ents = prof.get("Entitlements") or {}

# ---- Mach-O files
paths = sorted(glob.glob(os.path.join(raw, "macho-*.path")), key=lambda p: int(re.findall(r"\d+", os.path.basename(p))[0]))
main_exe = info.get("CFBundleExecutable")
if not paths:
    add("FAIL", "Mach-O", "files", "no Mach-O found in the bundle")
for p in paths:
    i = re.findall(r"\d+", os.path.basename(p))[0]
    rel = open(p).read().strip()
    is_main = rel == main_exe
    archs, err = load(f"archs-{i}")
    if archs is None:
        add("FAIL", rel, "architectures", err)
    else:
        names = [a.get("name") for a in (archs.get("architectures") or {}).get("items", [])]
        bad = [n for n in names if n != "arm64"]
        if bad:
            add("FAIL", rel, "architectures", f"{names}: only arm64 is accepted for App Store device builds (no x86_64/arm64e/armv7 slices)")
    mo, err = load(f"macho-{i}")
    if mo is None:
        add("FAIL", rel, "inspect-macho", err)
    else:
        bm = (mo.get("build_metadata") or {}).get("items") or []
        if not bm:
            add("FAIL", rel, "LC_BUILD_VERSION", "no build version / version-min load command")
        for b in bm:
            if str(b.get("platform")).upper() not in ("IOS", "2"):
                add("FAIL", rel, "platform", f"{b.get('platform')} (expected IOS; simulator/macOS/Catalyst slices are rejected, ITMS-90087 class)")
            s = ver(b.get("sdk", ""))
            if is_main and s and s[0] < 26:
                add("FAIL", rel, "SDK", f"linked against SDK {b.get('sdk')} < 26")
            mn = ver(b.get("minimum_os", ""))
            if is_main and mn and mos and mn != mos:
                add("WARN", rel, "minos", f"LC_BUILD_VERSION minos {b.get('minimum_os')} != MinimumOSVersion {info.get('MinimumOSVersion')}")
        for lc in (mo.get("load_commands") or {}).get("items", []):
            if lc.get("kind") in ("LC_ENCRYPTION_INFO", "LC_ENCRYPTION_INFO_64") and str(lc.get("fields", {}).get("cryptid")) not in ("0", "None"):
                add("FAIL", rel, "encryption", "cryptid != 0: FairPlay-encrypted binary (re-uploading a decrypted store build?)")
        for d in (mo.get("dependencies") or {}).get("items", []):
            path = str(d.get("path", ""))
            if path.startswith("/") and not path.startswith(("/usr/lib/", "/System/Library/")):
                add("FAIL", rel, "dylib path", f"links {path}: absolute non-system path (ITMS-90338 class)")
    sig, err = load(f"sig-{i}")
    if sig is None:
        add("FAIL", rel, "signature", err)
        continue
    if not sig.get("signed"):
        add("FAIL", rel, "signature", "unsigned (ITMS-90035)")
        continue
    auth = (sig.get("authorities") or [""])[0]
    if not re.match(r"(Apple|iPhone) Distribution: ", auth or ""):
        add("FAIL", rel, "signer", f"{auth!r} is not an Apple/iPhone Distribution certificate")
    team = sig.get("team_identifier")
    if not team:
        add("FAIL", rel, "TeamIdentifier", "not set in the CodeDirectory (sign with an Apple-issued distribution cert, or pass --team-name)")
    elif prof_team and team != prof_team:
        add("FAIL", rel, "TeamIdentifier", f"{team} != profile team {prof_team}")
    dr = str(sig.get("designated_requirement") or "")
    if "anchor apple generic" not in dr:
        add("WARN", rel, "designated requirement", f"{dr!r} does not use 'anchor apple generic' (self-signed or non-Apple cert?)")
    if is_main:
        ents = sig.get("entitlements") or {}
        if ents.get("get-task-allow") is True:
            add("FAIL", rel, "get-task-allow", "true (ITMS-90164)")
        bid = info.get("CFBundleIdentifier")
        if prof_prefix and ents.get("application-identifier") != f"{prof_prefix}.{bid}":
            add("FAIL", rel, "application-identifier", f"{ents.get('application-identifier')!r} != {prof_prefix}.{bid}")
        if prof and bool(ents.get("beta-reports-active")) != bool(prof_ents.get("beta-reports-active")):
            add("FAIL", rel, "beta-reports-active", "differs between profile and signed entitlements")
        for k in ents:
            if prof_ents and k not in prof_ents:
                add("FAIL", rel, "entitlement not in profile", k + " (ITMS-90161/90164 class)")

# ---- nested bundles
for p in sorted(glob.glob(os.path.join(raw, "appex-plist-*.path"))):
    i = re.findall(r"\d+", os.path.basename(p))[0]
    rel = open(p).read().strip()
    v, err = load(f"appex-plist-{i}")
    if v is None:
        add("FAIL", rel, "Info.plist", err)
        continue
    v = v.get("value") or {}
    if v.get("DTSDKName") != info.get("DTSDKName"):
        add("WARN", rel, "DTSDKName", f"{v.get('DTSDKName')!r} != app {info.get('DTSDKName')!r}")
    if not str(v.get("CFBundleIdentifier", "")).startswith(str(info.get("CFBundleIdentifier")) + "."):
        add("FAIL", rel, "CFBundleIdentifier", f"{v.get('CFBundleIdentifier')!r} is not prefixed by the app's bundle ID (ITMS-90076 class)")
    if v.get("CFBundleShortVersionString") != info.get("CFBundleShortVersionString") or v.get("CFBundleVersion") != info.get("CFBundleVersion"):
        add("WARN", rel, "version", "CFBundleShortVersionString/CFBundleVersion differ from the app (ITMS-90473 warning)")

# ---- privacy manifest
if not os.path.exists(os.path.join(raw, "app-privacy.json")):
    add("WARN", "PrivacyInfo.xcprivacy", "present", "no privacy manifest in the app (needed when using required-reason APIs)")

# ---- IPA layout (plain zip read, not rea)
if ipa:
    with zipfile.ZipFile(ipa) as z:
        tops = sorted({n.split("/")[0] for n in z.namelist()})
    extra = [t for t in tops if t not in ("Payload", "SwiftSupport", "Symbols", "BCSymbolMaps")]
    if extra:
        add("WARN", "ipa", "top level", f"unexpected entries {extra}")
    if "Payload" not in tops:
        add("FAIL", "ipa", "Payload", "missing")

order = {"FAIL": 0, "WARN": 1, "INFO": 2}
findings.sort(key=lambda f: order[f["level"]])
lines = []
for f in findings:
    lines.append(f"{f['level']:4}  {f['area']}: {f['check']}: {f['detail']}")
n_fail = sum(f["level"] == "FAIL" for f in findings)
n_warn = sum(f["level"] == "WARN" for f in findings)
lines.append(f"\n{n_fail} FAIL, {n_warn} WARN, {len(findings) - n_fail - n_warn} INFO")
text = "\n".join(lines)
print(text)
json.dump({"findings": findings, "fail": n_fail, "warn": n_warn}, open(os.path.join(raw, "report.json"), "w"), indent=1)
open(os.path.join(raw, "report.txt"), "w").write(text + "\n")
sys.exit(1 if n_fail else 0)
PY
status=$?
set -e

if [ -n "$out_dir" ]; then
    mkdir -p "$out_dir"
    cp "$raw"/* "$out_dir"/
    echo "raw rea output and report written to $out_dir" >&2
fi
exit "$status"
