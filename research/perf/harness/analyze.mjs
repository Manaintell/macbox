// research/perf: turn one run's raw outputs into a single JSON with per-op stats.
// Usage: node analyze.mjs <outdir (extracted out-*.tgz)> <client-*.json> <result.json>
// Stats follow docs/BENCHMARKS.md: median, p95 (nearest rank, n>=20 only), mean, sd (n-1),
// min, max, outliers by modified Z-score > 1.4826*10 (flagged, never dropped).
import fs from 'fs'
import path from 'path'

const [dir, clientFile, outFile] = process.argv.slice(2)

function stats(xs) {
  const a = xs.map(Number).filter(Number.isFinite).sort((p, q) => p - q)
  const n = a.length
  if (!n) return { n: 0 }
  const med = n % 2 ? a[(n - 1) / 2] : (a[n / 2 - 1] + a[n / 2]) / 2
  const mean = a.reduce((s, x) => s + x, 0) / n
  const sd = n > 1 ? Math.sqrt(a.reduce((s, x) => s + (x - mean) ** 2, 0) / (n - 1)) : 0
  const dev = a.map(x => Math.abs(x - med)).sort((p, q) => p - q)
  let mad = n % 2 ? dev[(n - 1) / 2] : (dev[n / 2 - 1] + dev[n / 2]) / 2
  if (mad === 0) mad = Number.EPSILON
  const outliers = a.filter(x => Math.abs(x - med) / mad > 1.4826 * 10).length
  const r = v => Math.round(v * 100) / 100
  return {
    n, median: r(med), p95: n >= 20 ? r(a[Math.ceil(0.95 * n) - 1]) : null, mean: r(mean), sd: r(sd),
    min: r(a[0]), max: r(a[n - 1]), outliers,
  }
}

const out = { groups: {} }
const add = (group, samples) => {
  const g = (out.groups[group] ||= {})
  for (const [k, v] of Object.entries(samples)) g[k] = { ...stats(Array.isArray(v) ? v : [v]), raw: v }
}
for (const f of ['cli.tsv', 'profile.tsv']) {
  const p = path.join(dir, f)
  if (!fs.existsSync(p)) continue
  const m = {}
  for (const l of fs.readFileSync(p, 'utf8').split('\n').filter(Boolean)) {
    const [k, v] = l.split('\t'); (m[k] ||= []).push(Number(v))
  }
  add(f.replace('.tsv', ''), m)
}
for (const f of fs.readdirSync(dir).filter(f => f.endsWith('.json'))) {
  const j = JSON.parse(fs.readFileSync(path.join(dir, f), 'utf8'))
  if (j.samples_ms) add(f.replace('.json', ''), j.samples_ms)
  if (j.sizes) add(f.replace('.json', '') + '_sizes', j.sizes)
  if (j.notes) out.groups[f.replace('.json', '') + '_notes'] = j.notes
  if (j.groups && j.label) out.groups['res_' + j.label] = j
  if (j.results || j.scenarios) out.groups.macbox_bench = j
}
if (clientFile && fs.existsSync(clientFile)) {
  const c = JSON.parse(fs.readFileSync(clientFile, 'utf8'))
  out.client = c
  out.groups.client = { commands_run_noop_ms: stats(c.client.commands_run_noop_ms) }
}
fs.writeFileSync(outFile, JSON.stringify(out, null, 1))
console.log('wrote', outFile)
