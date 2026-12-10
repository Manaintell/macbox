// publish-dry-run: `macbox publish --dry-run` on a synthetic iOS .app built in the sandbox
// (real arm64 iOS Mach-O linked with clang + ld64.lld, self-signed p12, synthetic profile,
// Xcode identity JSON). Packages, signs with real rcodesign, writes the .ipa and preflights it
// (it must end with exit 0, or stop at the ipa preflight only on signer-not-apple).
// SPDX-License-Identifier: MIT OR Apache-2.0
import { CARGO_ENV, EVALS, macbox } from '../lib/common.mjs'

const W = '/home/user/pub'
const RCS_VER = '0.29.0'
const RCS_URL = `https://github.com/indygreg/apple-platform-rs/releases/download/apple-codesign%2F${RCS_VER}/apple-codesign-${RCS_VER}-x86_64-unknown-linux-musl.tar.gz`

export default {
  name: 'publish-dry-run',
  description: '`macbox publish --dry-run` on a synthetic .app (real arm64 iOS Mach-O, self-signed p12, synthetic profile): an .ipa with Payload/<App>.app/Assets.car is written and signed by rcodesign and the signed-ipa preflight runs; with the self-signed p12 it must exit 0 or stop only on signer-not-apple.',
  async run(ctx) {
    const box = ctx.box
    await box.sh(`rm -rf ${W} && mkdir -p ${W} && cp ${EVALS}/fixtures/publish/* ${W}/`)

    // rcodesign: the upstream release binary; fall back to `cargo install`.
    const rcs = await ctx.time('rcodesign_install', () =>
      box.sh(
        `cd ${W} && (curl -fsSL ${RCS_URL} -o rcs.tgz && tar -xzf rcs.tgz && cp apple-codesign-*/rcodesign ./rcodesign) > /tmp/eval-rcs.log 2>&1 || (${CARGO_ENV} cargo install apple-codesign --locked --root ${W}/rcs >> /tmp/eval-rcs.log 2>&1 && cp ${W}/rcs/bin/rcodesign ./rcodesign); ./rcodesign --version`,
        { timeoutMs: 1_500_000 },
      ),
    )
    if (rcs.code !== 0) {
      ctx.skip(`rcodesign unavailable: neither ${RCS_URL} nor \`cargo install apple-codesign --locked\` worked (${(rcs.stdout + rcs.stderr).slice(-200)})`)
      return
    }
    ctx.note(`rcodesign: ${rcs.stdout.trim()}`)

    // A real (tiny) arm64 iOS executable: clang + ld64.lld against a libSystem .tbd stub.
    const exe = await box.sh(
      `cd ${W} && clang -target arm64-apple-ios17.0 -c main.c -o main.o && ld64.lld -arch arm64 -platform_version ios 17.0 26.1 -o EvalApp main.o -L. -lSystem && file EvalApp`,
    )
    ctx.check('arm64 iOS Mach-O linked on Linux', /Mach-O 64-bit arm64 executable/.test(exe.stdout), 'Mach-O 64-bit arm64 executable', (exe.stdout + exe.stderr).trim().slice(0, 300))
    if (exe.code !== 0) return
    const prep = await box.sh(
      [
        `cd ${W}`,
        'mkdir -p EvalApp.app && cp EvalApp EvalApp.app/ && cp Info.plist EvalApp.app/Info.plist',
        `convert -size 1024x1024 xc:'#2f6fed' -fill white -draw 'circle 512,512 512,200' -alpha off PNG24:icon.png`,
        // Self-signed stand-in for an "Apple Distribution" certificate (not Apple-issued).
        `openssl req -x509 -newkey rsa:2048 -nodes -days 365 -keyout key.pem -out cert.pem -subj '/CN=Apple Distribution: macbox evals (EVALTEAM01)/OU=EVALTEAM01/O=macbox evals/C=US' 2>/dev/null`,
        'openssl pkcs12 -export -inkey key.pem -in cert.pem -out dist.p12 -passout pass:evalpw -certpbe PBE-SHA1-3DES -keypbe PBE-SHA1-3DES -macalg sha1',
        // Profile: the plist inside a CMS-like envelope (only the plist is parsed).
        `(printf '\\x30\\x82\\x1f\\x00\\x06\\x09\\x2a\\x86\\x48'; cat profile.plist; printf '\\xa0\\x82\\x0b\\xff\\x30\\x82') > EvalApp.mobileprovision`,
        'ls -la',
      ].join(' && '),
    )
    ctx.check('fixtures prepared (bundle, icon, p12, profile)', prep.code === 0, 0, (prep.stdout + prep.stderr).slice(-400))
    if (prep.code !== 0) return

    const pub = await ctx.time('publish_dry_run', () =>
      macbox(
        box,
        `-v publish ${W}/EvalApp.app --profile ${W}/EvalApp.mobileprovision --p12 ${W}/dist.p12 --p12-password-env EVAL_P12_PW --icon ${W}/icon.png --xcode ${W}/xcode-identity.json --uses-non-exempt-encryption false --rcodesign ${W}/rcodesign --output ${W}/EvalApp.ipa --dry-run > ${W}/publish.log 2>&1`,
        { env: 'EVAL_P12_PW=evalpw', timeoutMs: 600_000 },
      ),
    )
    const log = await box.readText(`${W}/publish.log`).catch(() => '')
    ctx.saveText('publish.log', log)
    ctx.note(`macbox publish --dry-run exit ${pub.code}`)
    // Newer macbox rejects a non-Apple signer at the ipa preflight (error[signer-not-apple]).
    // Our p12 is self-signed, so that stop is the correct outcome; older commits exit 0.
    const errIds = [...log.matchAll(/error\[([a-z0-9-]+)\]/g)].map((m) => m[1])
    const ipaStop = /publish stopped at ipa preflight \(before upload\)/.test(log)
    const signerOnly = ipaStop && errIds.length > 0 && errIds.every((id) => id === 'signer-not-apple' || id === 'icon-name-missing' || id === 'assets-car-missing')
    const outcome = pub.code === 0 ? 'exit 0 (no Apple-chain check)' : signerOnly ? 'stopped at ipa preflight: signer-not-apple only' : `exit ${pub.code}: ${[...new Set(errIds)].join(', ')}`
    ctx.check('publish --dry-run ends as expected (exit 0, or stopped at ipa preflight by signer-not-apple only)', pub.code === 0 || signerOnly, 'exit 0 | ipa preflight stop with only signer-not-apple', outcome)
    const appPre = (log.match(/preflight of the \.app \(before packaging\): .*/) || [null])[0]
    ctx.check('the .app preflight ran (report line, or its findings logged)', !!appPre || /code=icon-name-missing/.test(log), '.app preflight findings', appPre || (log.match(/.*code=icon-name-missing.*/) || [null])[0])
    ctx.check('packaging was reached ("packaged App Store ipa")', /packaged App Store ipa/.test(log), 'packaged App Store ipa', null)
    ctx.check('no upload attempted (report says skipped, or stopped before upload)', /upload: skipped \(dry run\)/.test(log) || ipaStop, 'upload skipped / before upload', null)
    ctx.check('no network / App Store Connect key was needed', !/App Store Connect API key/.test(log), 'no ASC key error', null)

    const ls = await box.sh(`cd ${W} && unzip -l EvalApp.ipa`)
    ctx.saveText('ipa-listing.txt', ls.stdout)
    ctx.check('EvalApp.ipa was written', ls.code === 0, 'zip', ls.code === 0 ? 'zip' : ls.stderr.slice(0, 200))
    ctx.check('ipa has Payload/EvalApp.app/Assets.car', /Payload\/EvalApp\.app\/Assets\.car/.test(ls.stdout), 'Payload/EvalApp.app/Assets.car', null)
    ctx.check('ipa has embedded.mobileprovision', /Payload\/EvalApp\.app\/embedded\.mobileprovision/.test(ls.stdout), 'embedded.mobileprovision', null)
    ctx.check('ipa has _CodeSignature/CodeResources (rcodesign signed the bundle)', /Payload\/EvalApp\.app\/_CodeSignature\/CodeResources/.test(ls.stdout), '_CodeSignature/CodeResources', null)
    const info = await box.sh(`cd ${W} && rm -rf ipa-x && mkdir ipa-x && cd ipa-x && unzip -q ../EvalApp.ipa && python3 -c "import plistlib;d=plistlib.load(open('Payload/EvalApp.app/Info.plist','rb'));print(d.get('CFBundleIconName'),d.get('DTXcode'),d.get('DTSDKName'),d.get('ITSAppUsesNonExemptEncryption'))"`)
    const [icon, dtx, sdk, enc] = info.stdout.trim().split(' ')
    ctx.check('Info.plist got CFBundleIconName', icon && icon !== 'None', 'AppIcon (any)', icon)
    ctx.check('Info.plist stamped with DT* keys from the Xcode identity', dtx === '2610' && sdk === 'iphoneos26.1', 'DTXcode=2610 DTSDKName=iphoneos26.1', { dtx, sdk })
    ctx.check('ITSAppUsesNonExemptEncryption=false set', enc === 'False', 'False', enc)
    const sig = await box.sh(`cd ${W}/ipa-x && ${W}/rcodesign print-signature-info Payload/EvalApp.app/EvalApp 2>&1 | grep -iE 'team|identifier|cms|entitlement' | head -8`)
    ctx.check('the executable carries a CMS signature', /cms/i.test(sig.stdout), 'cms present', sig.stdout.trim().slice(0, 400))

    // The ipa preflight must run after packaging and report 0 errors for this app.
    const ipaPre = log.match(/preflight of the signed \.ipa: (\d+) error\(s\), (\d+) warning\(s\)/)
    ctx.check('the signed .ipa preflight ran (0 errors, or only signer-not-apple)', (ipaPre && ipaPre[1] === '0') || signerOnly, 'ipa preflight: 0 errors | signer-not-apple', ipaPre ? ipaPre[0] : outcome)
    ctx.note(`publish outcome: ${outcome}`)
    const findings = log.split('\n').filter((l) => /^\s+(error|warning)\[/.test(l)).map((l) => l.trim())
    if (appPre) ctx.note(`${appPre}: ${findings.join(' | ')} (the .app errors are the icon/Assets.car that packaging then adds from --icon)`)
    if (ipaPre && pub.code === 0) ctx.note(`${ipaPre[0]}; the self-signed (non-Apple) certificate was not flagged by the offline preflight`)
    ctx.mem = await box.memory()
  },
}
