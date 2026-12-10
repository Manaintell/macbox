// Shared eval harness: E2B sandbox wrapper, assertion recorder, result model.
// SPDX-License-Identifier: MIT OR Apache-2.0
import fs from 'fs'
import path from 'path'
import { createRequire } from 'module'

/** Load the `e2b` SDK. ESM imports ignore NODE_PATH, so resolve through createRequire, which
 *  honours NODE_PATH, or $E2B_SDK_DIR (a directory containing node_modules/e2b). */
export function loadE2b() {
  const require = createRequire(import.meta.url)
  const dir = process.env.E2B_SDK_DIR
  if (dir) return createRequire(path.join(path.resolve(dir), 'noop.js'))('e2b')
  return require('e2b')
}

/** Set E2B_API_KEY from ~/.e2b/config.json (projectApiKey) unless already set. Never printed. */
export function loadApiKey() {
  if (process.env.E2B_API_KEY) return
  const p = path.join(process.env.HOME || '', '.e2b', 'config.json')
  const cfg = JSON.parse(fs.readFileSync(p, 'utf8'))
  if (!cfg.projectApiKey) throw new Error('no projectApiKey in ~/.e2b/config.json and no E2B_API_KEY')
  process.env.E2B_API_KEY = cfg.projectApiKey
}

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

/** Thin wrapper over an E2B sandbox: every command is logged with its exit code and time. */
export class Box {
  constructor(sbx, logFile) {
    this.sbx = sbx
    this.logFile = logFile
  }

  log(s) {
    fs.appendFileSync(this.logFile, s.endsWith('\n') ? s : s + '\n')
  }

  /** Run a shell command; never throws on a non-zero exit. Returns {code, stdout, stderr, ms}.
   *  Anything that leaves a daemon behind must redirect its fds to files (pipe EOF never comes). */
  async sh(cmd, { timeoutMs = 120_000, user, cwd, envs, quiet = false } = {}) {
    const t0 = Date.now()
    let res
    try {
      const r = await this.sbx.commands.run(cmd, { timeoutMs, user, cwd, envs })
      res = { code: r.exitCode, stdout: r.stdout, stderr: r.stderr }
    } catch (e) {
      if (e && e.result) res = { code: e.result.exitCode, stdout: e.result.stdout, stderr: e.result.stderr }
      else res = { code: -1, stdout: '', stderr: String((e && e.message) || e) }
    }
    res.ms = Date.now() - t0
    const out = (res.stdout + (res.stderr ? '\n[stderr]\n' + res.stderr : '')).trim()
    this.log(`\n$ ${cmd}\n${quiet ? out.slice(-400) : out.slice(-6000)}\n[exit ${res.code}, ${(res.ms / 1000).toFixed(1)} s]`)
    return res
  }

  async write(remote, data) {
    await this.sbx.files.write(remote, data)
  }

  async read(remote) {
    return Buffer.from(await this.sbx.files.read(remote, { format: 'bytes' }))
  }

  async readText(remote) {
    return await this.sbx.files.read(remote)
  }

  /** Copy a sandbox file to a local path. Returns its size, or -1 if missing. */
  async download(remote, local) {
    try {
      const b = await this.read(remote)
      fs.mkdirSync(path.dirname(local), { recursive: true })
      fs.writeFileSync(local, b)
      return b.length
    } catch (e) {
      this.log(`download ${remote} failed: ${e.message}`)
      return -1
    }
  }

  /** Upload every file under a local directory to a sandbox directory. */
  async uploadDir(localDir, remoteDir) {
    const walk = (d) =>
      fs.readdirSync(d, { withFileTypes: true }).flatMap((e) => {
        const p = path.join(d, e.name)
        return e.isDirectory() ? walk(p) : e.isFile() ? [p] : []
      })
    for (const f of walk(localDir)) {
      await this.write(path.posix.join(remoteDir, path.relative(localDir, f).split(path.sep).join('/')), fs.readFileSync(f))
    }
  }

  /** Sandbox memory in use (MB, `free -m` "used") and the largest processes by RSS. */
  async memory() {
    const r = await this.sh(`free -m | awk '/^Mem:/{print $3}'; ps -eo rss=,comm= --sort=-rss | head -8`, { quiet: true })
    const lines = r.stdout.trim().split('\n')
    const used = parseInt(lines[0], 10)
    const top = lines.slice(1).map((l) => {
      const m = l.trim().match(/^(\d+)\s+(.*)$/)
      return m ? { comm: m[2], rss_mb: Math.round(parseInt(m[1], 10) / 1024) } : null
    }).filter(Boolean)
    return { used_mb: Number.isFinite(used) ? used : null, top }
  }
}

/** Per-scenario context: assertions, timings, notes, artifacts. */
export class Ctx {
  constructor({ name, box, outDir, shared, args }) {
    this.name = name
    this.box = box
    this.outDir = outDir // local results/<ts>/<scenario>/attempt-N
    this.shared = shared
    this.args = args
    this.assertions = []
    this.timings = {}
    this.notes = []
    this.artifacts = []
    this.skipReason = null
    fs.mkdirSync(outDir, { recursive: true })
  }

  /** Record an assertion. `knownIssue` marks a failure that matches a documented bug. */
  check(name, passed, expected, actual, { knownIssue } = {}) {
    const a = { name, passed: !!passed, expected, actual }
    if (!passed && knownIssue) a.known_issue = knownIssue
    this.assertions.push(a)
    this.box.log(`ASSERT ${a.passed ? 'PASS' : 'FAIL'} ${name}: expected ${JSON.stringify(expected)}, actual ${JSON.stringify(actual)}`)
    return a.passed
  }

  note(s) {
    this.notes.push(s)
    this.box.log(`NOTE ${s}`)
  }

  skip(reason) {
    this.skipReason = reason
  }

  /** Time an async step; stores ms under `key`. */
  async time(key, fn) {
    const t0 = Date.now()
    try {
      return await fn()
    } finally {
      this.timings[key] = Date.now() - t0
    }
  }

  /** Download a sandbox file into this attempt's directory; returns the local path or null. */
  async artifact(remote, name) {
    const local = path.join(this.outDir, name)
    const n = await this.box.download(remote, local)
    if (n < 0) return null
    this.artifacts.push(local)
    return local
  }

  saveText(name, text) {
    const local = path.join(this.outDir, name)
    fs.writeFileSync(local, text)
    this.artifacts.push(local)
    return local
  }
}

/** pass | fail | known_issue | skipped from a finished context. */
export function statusOf(ctx, error) {
  if (error) return 'fail'
  if (ctx.skipReason) return 'skipped'
  const failing = ctx.assertions.filter((a) => !a.passed)
  if (ctx.assertions.length === 0) return 'fail'
  if (failing.length === 0) return 'pass'
  if (failing.every((a) => a.known_issue)) return 'known_issue'
  return 'fail'
}

/** Quote a string for /bin/sh. */
export const q = (s) => `'${String(s).replace(/'/g, `'\\''`)}'`
