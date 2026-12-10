// mcp-contract: the MCP surface an agent sees. tools/list is complete and well-formed; a tool the
// backend cannot do, bad arguments and an unknown tool give errors with hints, not a crash.
// SPDX-License-Identifier: MIT OR Apache-2.0
import { runMcp, step } from '../lib/common.mjs'

export default {
  name: 'mcp-contract',
  description: 'macbox mcp (darling backend): tools/list matches the committed #[tool] set; unsupported op, invalid args, unknown tool -> isError/JSON-RPC error with hint; server keeps answering.',
  async run(ctx) {
    const expected = ctx.shared.expectedTools // parsed from server.rs at the pinned commit
    const steps = [
      { label: 'list', method: 'tools/list' },
      { label: 'unsupported', tool: 'ui_tree', args: {} },
      { label: 'bad_coord', tool: 'tap', args: { x: -5, y: 10 } },
      { label: 'missing_path', tool: 'install', args: { path: '/nonexistent/Nope.app' } },
      { label: 'empty_bundle', tool: 'launch', args: { bundle_id: '' } },
      { label: 'unknown_tool', raw_method: 'tools/call', params: { name: 'no_such_tool', arguments: {} } },
      { label: 'status_after', tool: 'status', args: {} },
    ]
    const t = await runMcp(ctx, {
      backend: 'darling',
      steps,
      tag: 'contract',
      env: 'MACBOX_DARLING_STATE=/tmp/eval-mcp-contract-state',
      timeoutMs: 300_000,
    })
    if (!ctx.check('MCP session ran and produced a transcript', !!t, 'transcript', t ? 'transcript' : 'none')) return

    const init = t.initialize && t.initialize.response && t.initialize.response.result
    ctx.check('initialize returns serverInfo.name "macbox"', init && init.serverInfo && init.serverInfo.name === 'macbox', 'macbox', init && init.serverInfo && init.serverInfo.name)
    ctx.check('initialize advertises the tools capability', !!(init && init.capabilities && init.capabilities.tools), 'capabilities.tools', init && init.capabilities)

    const list = step(t, 'list')
    const tools = (list && list.response && list.response.result && list.response.result.tools) || []
    const names = tools.map((x) => x.name).sort()
    ctx.timings.tools_list_ms = list && list.ms
    const missing = expected.filter((n) => !names.includes(n))
    const extra = names.filter((n) => !expected.includes(n))
    ctx.check('tools/list contains every #[tool] in server.rs at the pinned commit', missing.length === 0, expected, { names, missing })
    ctx.check('tools/list has no tools beyond server.rs', extra.length === 0, [], extra)
    ctx.check(`tool count equals #[tool] count (${expected.length})`, names.length === expected.length, expected.length, names.length)
    const badDesc = tools.filter((x) => !x.description || x.description.length < 20).map((x) => x.name)
    ctx.check('every tool has a description (>= 20 chars)', badDesc.length === 0, [], badDesc)
    const badSchema = tools.filter((x) => !x.inputSchema || x.inputSchema.type !== 'object').map((x) => x.name)
    ctx.check('every tool has an object inputSchema', badSchema.length === 0, [], badSchema)
    const tapTool = tools.find((x) => x.name === 'tap')
    const req = (tapTool && tapTool.inputSchema && tapTool.inputSchema.required) || []
    ctx.check('tap schema requires x and y', req.includes('x') && req.includes('y'), ['x', 'y'], req)

    const errCase = (label, mustContain) => {
      const s = step(t, label)
      const txt = (s && s.text) || ''
      ctx.check(`${label}: tools/call result has isError=true (not a JSON-RPC failure or crash)`, s && s.is_error && !s.error, true, s ? { is_error: s.is_error, transport_error: s.error } : 'no step')
      ctx.check(`${label}: message carries a "Hint:" line`, /\nHint: \S/.test(txt), 'Hint: ...', txt.slice(0, 300))
      if (mustContain) ctx.check(`${label}: message mentions ${mustContain}`, new RegExp(mustContain, 'i').test(txt), mustContain, txt.slice(0, 300))
    }
    errCase('unsupported', 'unsupported|cannot|not support')
    errCase('bad_coord', 'x')
    errCase('missing_path', 'does not exist')
    errCase('empty_bundle', 'bundle_id')

    const u = step(t, 'unknown_tool')
    const uerr = u && u.response && u.response.error
    ctx.check('unknown tool: JSON-RPC error response (server did not crash)', !!uerr || (u && u.is_error), 'error object', u ? u.response : 'no step')

    const st = step(t, 'status_after')
    ctx.check('status still answers after the error cases', st && !st.error && !st.is_error && st.text.length > 0, 'non-error text', st ? { error: st.error, is_error: st.is_error, text: (st.text || '').slice(0, 200) } : 'no step')
    ctx.check('server exits 0 when stdin closes', t.exit_code === 0, 0, t.exit_code)
    ctx.mem = await ctx.box.memory()
  },
}
