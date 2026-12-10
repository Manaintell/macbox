// research/perf: print markdown tables (median / p95 / n / outliers) for two analyzed runs side by side.
// Usage: node tables.mjs <a.json> <b.json>   (output of analyze.mjs)
import fs from 'fs'
const [a, b] = process.argv.slice(2).map(f => JSON.parse(fs.readFileSync(f, 'utf8')))
const cell = s => (s && s.n ? `${fmt(s.median)} / ${s.p95 == null ? '—' : fmt(s.p95)} (n=${s.n}${s.outliers ? `, ${s.outliers} out` : ''})` : 'n/a')
const fmt = v => (v >= 100 ? v.toFixed(0) : v >= 10 ? v.toFixed(1) : v.toFixed(2))
for (const g of Object.keys(a.groups)) {
  const ga = a.groups[g], gb = (b.groups || {})[g] || {}
  const keys = Object.keys(ga).filter(k => ga[k] && typeof ga[k] === 'object' && 'n' in ga[k])
  if (!keys.length) continue
  console.log(`\n### ${g}\n\n| op | 2 vCPU: median / p95 ms | 4 vCPU: median / p95 ms |\n|---|---|---|`)
  for (const k of keys) console.log(`| ${k} | ${cell(ga[k])} | ${cell(gb[k])} |`)
}
