// electron-observe-act: the batched MCP tools an agent should prefer. One `observe` with
// only_interactive (find the input and the Add button), then one `act` batch
// (tap_element -> type -> tap at the Add button's centre read from observe -> wait_for_element "Items: 1")
// with an observe afterwards, then `observe since:"last"` (change detection).
// SPDX-License-Identifier: MIT OR Apache-2.0
import { runMcp, step } from '../lib/common.mjs'
import { prepareElectron } from './electron_todo.mjs'

const LPATH = '/home/user/evaltodo/dist/linux-unpacked'
const ITEM = 'Buy milk'

export default {
  name: 'electron-observe-act',
  description: 'Electron todo app via `macbox --backend electron mcp` using the batched tools: observe(only_interactive) lists the input and Add button with frames; one act (tap_element, type, tap at the observed Add centre, wait_for_element "Items: 1") with observe shows "Items: 1" and the item; observe since:"last" reports unchanged parts.',
  async run(ctx) {
    const box = ctx.box
    // Reuse electron-todo's build when it ran earlier in this sandbox.
    let lpath = LPATH
    if ((await box.sh(`test -d ${LPATH} && ls ${LPATH} | grep -q .`)).code !== 0) {
      lpath = await prepareElectron(ctx)
      if (!lpath) return
    } else ctx.note(`reusing the electron-todo build at ${LPATH}`)

    const steps = [
      { label: 'boot', tool: 'boot', timeout: 120 },
      { label: 'install', tool: 'install', args: { path: lpath } },
      { label: 'launch', tool: 'launch', args: { bundle_id: 'dev.macbox.evaltodo' }, timeout: 120 },
      { label: 'tools', method: 'tools/list' },
      {
        label: 'observe',
        tool: 'observe',
        args: { only_interactive: true },
        until_contains: '"Add"',
        until_timeout: 60,
        save_image: '01-observe.img',
      },
      {
        label: 'act',
        tool: 'act',
        args: {
          steps: [
            { tap_element: { text: 'New todo' } },
            { type: { text: ITEM } },
            { tap: { x: { $from: 'observe', element: 'Add', coord: 'x' }, y: { $from: 'observe', element: 'Add', coord: 'y' } } },
            { wait_for_element: { text: 'Items: 1', timeout_ms: 5000 } },
          ],
          observe: { only_interactive: false },
        },
        save_image: '02-after-act.img',
      },
      { label: 'observe_since', tool: 'observe', args: { since: 'last' } },
      { label: 'shutdown', tool: 'shutdown' },
    ]
    const t = await ctx.time('mcp_flow', () => runMcp(ctx, { backend: 'electron', steps, tag: 'observe-act', timeoutMs: 600_000 }))
    if (!ctx.check('MCP session produced a transcript', !!t, 'transcript', null)) return
    for (const l of ['boot', 'install', 'launch']) {
      const s = step(t, l)
      ctx.check(`mcp ${l} succeeds`, s && !s.error && !s.is_error, 'success', s ? (s.error || s.text || '').slice(0, 300) : 'missing')
    }
    const names = ((step(t, 'tools') || {}).response?.result?.tools || []).map((x) => x.name)
    ctx.check('tools/list has observe, act and wait_for', ['observe', 'act', 'wait_for'].every((n) => names.includes(n)), ['observe', 'act', 'wait_for'], names)

    const o = step(t, 'observe') || {}
    const ot = o.text || ''
    ctx.saveText('observe.txt', ot)
    ctx.timings.observe_ms = o.ms
    ctx.check('observe succeeds', !o.error && !o.is_error, 'success', (o.error || ot).slice(0, 300))
    ctx.check('observe header says "interactive only"', /interactive only/.test(ot), 'UI (... interactive only ...)', ot.split('\n').find((l) => /^UI/.test(l)) || ot.slice(0, 200))
    ctx.check('observe lists the "New todo" text field with a frame', /"New todo" @[\d.]+,[\d.]+ [\d.]+x[\d.]+/.test(ot), '"New todo" @x,y wxh', ot.slice(0, 600))
    ctx.check('observe lists the "Add" button with a frame', /"Add" @[\d.]+,[\d.]+ [\d.]+x[\d.]+/.test(ot), '"Add" @x,y wxh', ot.slice(0, 600))
    ctx.check('only_interactive leaves out the static "Items: 0" text', !/Items: 0/.test(ot), 'no "Items: 0"', /Items: 0/.test(ot))
    ctx.check('observe includes a screenshot image', !!o.saved_image, 'image content block', o.saved_image || null)

    const a = step(t, 'act') || {}
    const at = a.text || ''
    ctx.saveText('act.txt', at)
    ctx.timings.act_ms = a.ms
    ctx.check('act succeeds (isError false)', !a.error && !a.is_error, 'success', (a.error || at).slice(0, 500))
    for (const [i, kind] of [[1, 'tap_element'], [2, 'type'], [3, 'tap'], [4, 'wait_for_element']]) {
      const re = new RegExp(`(^|\\n)\\s*${i}\\. ok `)
      ctx.check(`act step ${i} (${kind}) reported ok`, re.test(at), `${i}. ok ...`, (at.split('\n').find((l) => new RegExp(`^\\s*${i}\\. `).test(l)) || null))
    }
    const tapArgs = a.params?.arguments?.steps?.[2]?.tap
    ctx.note(`act tapped Add at ${JSON.stringify(tapArgs)} (centre read from observe)`)
    ctx.check('act observe shows "Items: 1"', /Items: 1/.test(at), 'Items: 1', (at.match(/Items: \d+/) || [null])[0])
    const inList = new RegExp(`listitem[^\\n]*\\n(?:[^\\n]*\\n){0,3}?[^\\n]*StaticText "${ITEM}"`).test(at)
    ctx.check(`act observe shows "${ITEM}" inside a listitem`, inList, `listitem > StaticText "${ITEM}"`, (at.match(/.*(listitem|Buy milk).*/g) || []).join(' | ') || null)
    ctx.check('the "New todo" field was cleared after Add', /textbox "New todo"/.test(at) && !at.includes(`val="${ITEM}"`), 'no val= on the field', (at.match(/textbox "New todo".*/) || [null])[0])
    ctx.check('act includes a screenshot image', !!a.saved_image, 'image content block', a.saved_image || null)

    const s = step(t, 'observe_since') || {}
    ctx.saveText('observe-since.txt', s.text || '')
    ctx.check('observe since:"last" succeeds and reports unchanged parts', !s.error && !s.is_error && /unchanged/i.test(s.text || ''), 'contains "unchanged"', (s.error || s.text || '').slice(0, 300))
    const sd = step(t, 'shutdown')
    ctx.check('mcp shutdown succeeds', sd && !sd.error && !sd.is_error, 'success', sd ? sd.text : 'missing')
    ctx.mem = await box.memory()
  },
}
