// template.mjs - E2B template "macbox-darling-themed": macbox-darling-6g + the macOS-like AppKit
// appearance layer and input fixes (runtime/fidelity/build-appkit-theme.sh) + Inter font mapping.
//
//   E2B_API_KEY=... node runtime/fidelity/e2b/template.mjs
// Needs the `e2b` npm package resolvable from this file (ESM ignores NODE_PATH: copy the file next
// to a node_modules with e2b and set MACBOX_REPO=<repo root>).
// SPDX-License-Identifier: MIT OR Apache-2.0
//
// Steps
//  1. start from the existing template macbox-darling-6g (Ubuntu 24.04, Darling debs
//     v0.1.20260608, clang-18/lld, Xvfb, xdotool, ImageMagick; the Darling prefix booted);
//  2. copy the parts of this repo the build needs to /opt/macbox (mac-cc + clean-room SDK headers,
//     runtime/fidelity, runtime/uikit/fonts);
//  3. as root: build MacboxTheme.backend with mac-cc and install it into Darling's
//     AppKit.framework/Versions/C/Resources/Backends, install fonts-inter + the fontconfig mapping;
//  4. as the sandbox user: restart the Darling prefix (it is an overlay of /usr/libexec/darling
//     and a running prefix can keep serving the old directory listing) and boot it again so the
//     snapshot starts warm;
//  5. smoke check: build and run the toggles gallery for 3 s and confirm the theme loaded.
// Nothing from Apple is used: the theme is drawn in code, the font is Inter (SIL OFL 1.1).
import { Template } from 'e2b'
import path from 'path'
import { fileURLToPath } from 'url'

const repo = process.env.MACBOX_REPO || path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..')
const ALIAS = process.env.TEMPLATE_ALIAS || 'macbox-darling-themed'

const t = Template({ fileContextPath: repo })
  .fromTemplate('macbox-darling-6g')
  .copy('runtime/scripts', '/opt/macbox/runtime/scripts', { user: 'root' })
  .copy('runtime/sdk', '/opt/macbox/runtime/sdk', { user: 'root' })
  .copy('runtime/fidelity/theme', '/opt/macbox/runtime/fidelity/theme', { user: 'root' })
  .copy('runtime/fidelity/apps', '/opt/macbox/runtime/fidelity/apps', { user: 'root' })
  .copy('runtime/fidelity/harness', '/opt/macbox/runtime/fidelity/harness', { user: 'root' })
  .copy('runtime/fidelity/linux', '/opt/macbox/runtime/fidelity/linux', { user: 'root' })
  .copy('runtime/fidelity/build-appkit-theme.sh', '/opt/macbox/runtime/fidelity/build-appkit-theme.sh', { user: 'root' })
  .copy('runtime/uikit/fonts', '/opt/macbox/runtime/uikit/fonts', { user: 'root' })
  .runCmd('chmod -R a+rX /opt/macbox && chmod +x /opt/macbox/runtime/scripts/* /opt/macbox/runtime/fidelity/*.sh /opt/macbox/runtime/fidelity/linux/*.sh', { user: 'root' })
  .runCmd('bash /opt/macbox/runtime/fidelity/build-appkit-theme.sh all /opt/macbox/theme-out', { user: 'root' })
  .runCmd('darling shutdown >/dev/null 2>&1 || true; timeout 180 darling shell true </dev/null >/dev/null 2>&1; echo prefix-restarted', { user: 'user' })
  .runCmd([
    'export DISPLAY=:99',
    '(xdpyinfo >/dev/null 2>&1 || (setsid Xvfb :99 -screen 0 1280x800x24 -nolisten tcp -extension MIT-SHM </dev/null >/tmp/xvfb.log 2>&1 & sleep 1))',
    'cd /opt/macbox/runtime/fidelity',
    '/opt/macbox/runtime/scripts/mac-cc -fobjc-arc -w -Iapps -framework AppKit -o /tmp/toggles apps/gallery_toggles.m harness/fidelity_capture.m',
    '(MACBOX_THEME_DEBUG=1 timeout 20 darling shell /Volumes/SystemRoot/tmp/toggles </dev/null >/tmp/smoke.log 2>&1 &) ; sleep 8',
    'grep -q "macbox-theme: installed" /tmp/smoke.log && echo THEME-SMOKE-OK || (cat /tmp/smoke.log; exit 1)',
    "(pkill -f '^/Volumes/SystemRoot/tmp/toggles' || true); (pkill -x Xvfb || true); rm -f /tmp/toggles /tmp/smoke.log; true",
  ].join(' && '), { user: 'user' })

const info = await Template.build(t, {
  alias: ALIAS, cpuCount: 4, memoryMB: 6144,
  onBuildLogs: (l) => { const s = String(l.message ?? l); if (/error|THEME|prefix-restarted|appkit-theme|fc-match/i.test(s)) console.log(s.slice(0, 240)) },
})
console.log('BUILT', ALIAS, JSON.stringify(info).slice(0, 300))
