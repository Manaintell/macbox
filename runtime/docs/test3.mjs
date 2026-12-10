import { Sandbox } from 'e2b'
import fs from 'fs'
const cfg = JSON.parse(fs.readFileSync(process.env.HOME + '/.e2b/config.json'))
process.env.E2B_API_KEY = cfg.projectApiKey
const sbx = await Sandbox.connect(fs.readFileSync('test-id.txt', 'utf8').trim())
await sbx.setTimeout(1_800_000)
const run = async (cmd, t = 400_000) => {
  const s = Date.now()
  try { const r = await sbx.commands.run(cmd, { timeoutMs: t }); console.log(`$ ${cmd.slice(0,140)}\n${(r.stdout + r.stderr).slice(-2500)}\n[exit ${r.exitCode}, ${((Date.now()-s)/1000).toFixed(1)}s]`) }
  catch (e) { console.log(`$ ${cmd.slice(0,140)}\n[FAILED ${((Date.now()-s)/1000).toFixed(1)}s] ${e.result ? (e.result.stdout + e.result.stderr).slice(-2500) : e.message}`) }
}
await sbx.files.write('/tmp/mb/hello.c', fs.readFileSync('/dev/stdin').toString() || '')
await sbx.files.write('/tmp/mb/hello.swift', 'import Foundation\nstruct P { let n: String }\nlet xs = (1...5).map { P(n: "item\\($0)") }\nprint("swift ok:", xs.map(\\.n).joined(separator: ","), ProcessInfo.processInfo.operatingSystemVersionString)\n')
await sbx.files.write('/tmp/mb/win.m', `#import <AppKit/AppKit.h>
int main(){ @autoreleasepool {
 [NSApplication sharedApplication]; [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
 NSWindow *w=[[NSWindow alloc] initWithContentRect:NSMakeRect(100,100,420,260) styleMask:(NSWindowStyleMaskTitled|NSWindowStyleMaskClosable) backing:NSBackingStoreBuffered defer:NO];
 [w setTitle:@"macbox on Linux"];
 NSButton *b=[NSButton buttonWithTitle:@"Tap me" target:nil action:nil]; [b setFrame:NSMakeRect(140,110,140,40)]; [[w contentView] addSubview:b];
 NSTextField *t=[NSTextField labelWithString:@"Hello from AppKit in an E2B sandbox"]; [t setFrame:NSMakeRect(40,190,360,24)]; [[w contentView] addSubview:t];
 [w makeKeyAndOrderFront:nil]; printf("window shown\\n"); fflush(stdout);
 [NSApp run]; } return 0; }
`)
const D = 'timeout 300 darling shell /bin/sh -c'
await run(`${D} "cd /Volumes/SystemRoot/tmp/mb && cc -o hello hello.c && file hello && ./hello world; echo exit=\\$?"`)
await run(`${D} "cd /Volumes/SystemRoot/tmp/mb && swiftc -o hs hello.swift 2>&1 | tail -5; ./hs; echo exit=\\$?"`)
await run(`${D} "cd /Volumes/SystemRoot/tmp/mb && clang -fobjc-arc -framework AppKit -o win win.m 2>&1 | tail -5; file win"`)
await run(`(Xvfb :99 -screen 0 1024x768x24 -nolisten tcp >/tmp/xvfb.log 2>&1 &) ; sleep 2; (DISPLAY=:99 timeout 120 darling shell /Volumes/SystemRoot/tmp/mb/win > /tmp/win.log 2>&1 &) ; sleep 45; cat /tmp/win.log | tail -15; DISPLAY=:99 xwininfo -root -tree | head -15; DISPLAY=:99 import -window root /tmp/shot.png && ls -l /tmp/shot.png; free -m | head -2; ps -eo rss,comm --sort=-rss | head -6`, 300_000)
try { const png = await sbx.files.read('/tmp/shot.png', { format: 'bytes' }); fs.writeFileSync('/private/tmp/claude-501/s/289008262194/scratchpad/e2b/appkit-shot.png', Buffer.from(png)); console.log('saved screenshot', png.length) } catch (e) { console.log('no screenshot', e.message) }
console.log('SANDBOX', sbx.sandboxId)
