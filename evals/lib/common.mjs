// Helpers shared by scenarios: sandbox paths, the macbox CLI, the in-sandbox MCP driver, images.
// SPDX-License-Identifier: MIT OR Apache-2.0
import fs from 'fs'
import path from 'path'
import { q } from './harness.mjs'

export const HOME = '/home/user'
export const SRC = `${HOME}/macbox` // `git archive <sha>` of the repo, extracted
export const EVALS = `${HOME}/evals` // evals/lib + evals/fixtures, uploaded
export const MACBOX = '/usr/local/bin/macbox' // symlink to the cargo-built binary
export const CARGO_ENV = `. ${HOME}/.cargo/env 2>/dev/null;`

/** Run `macbox <args>` in the sandbox. `env` is a string of VAR=value prefixes. */
export async function macbox(box, args, { env = '', timeoutMs = 180_000 } = {}) {
  return box.sh(`${env} ${MACBOX} ${args}`, { timeoutMs })
}

/** Parse the last JSON object in a string (CLI --json output). */
export function lastJson(s) {
  const lines = (s || '').trim().split('\n')
  for (let i = lines.length - 1; i >= 0; i--) {
    const t = lines.slice(i).join('\n').trim()
    if (!t.startsWith('{') && !t.startsWith('[')) continue
    try {
      return JSON.parse(t)
    } catch {
      /* keep going */
    }
  }
  return null
}

/**
 * Drive `macbox --backend <backend> mcp` with a list of steps (see lib/mcp_driver.py) and return
 * the transcript. Screenshots land in <ctx.outDir>/<name> locally.
 */
export async function runMcp(ctx, { backend, steps, tag, env = '', timeoutMs = 900_000 }) {
  const box = ctx.box
  const dir = `/tmp/eval-mcp-${tag}`
  await box.sh(`rm -rf ${dir} && mkdir -p ${dir}/shots`)
  await box.write(`${dir}/steps.json`, JSON.stringify(steps, null, 1))
  const r = await box.sh(
    `cd ${dir} && ${env} python3 ${EVALS}/lib/mcp_driver.py steps.json transcript.json shots -- ${MACBOX} --backend ${backend} mcp`,
    { timeoutMs },
  )
  ctx.timings[`mcp_session_${tag}`] = r.ms
  let transcript = null
  try {
    transcript = JSON.parse(await box.readText(`${dir}/transcript.json`))
  } catch (e) {
    ctx.note(`mcp transcript missing for ${tag}: ${e.message}; driver exit ${r.code}: ${(r.stdout + r.stderr).slice(-500)}`)
    return null
  }
  ctx.saveText(`mcp-${tag}-transcript.json`, JSON.stringify(transcript, null, 1))
  await ctx.artifact(`${dir}/transcript.json.stderr.log`, `mcp-${tag}-server-stderr.log`)
  for (const s of transcript.steps) {
    if (s.saved_image) {
      const local = await ctx.artifact(s.saved_image, path.basename(s.saved_image))
      s.local_image = local
    }
  }
  return transcript
}

/** The transcript step with this label (or undefined). */
export const step = (t, label) => (t && t.steps ? t.steps.find((s) => s.label === label) : undefined)

/** Count of differing pixels between two PNGs in the sandbox (ImageMagick `compare -metric AE`). */
export async function pixelDiff(box, a, b) {
  const r = await box.sh(`compare -metric AE -fuzz 2% ${q(a)} ${q(b)} null: 2>&1; true`, { quiet: true })
  const n = parseFloat((r.stdout || '').trim().split(/\s+/)[0])
  return Number.isFinite(n) ? n : null
}

/** Number of distinct colours in a PNG (a blank screenshot has 1). */
export async function colours(box, file) {
  const r = await box.sh(`identify -format '%k' ${q(file)} 2>/dev/null`, { quiet: true })
  const n = parseInt(r.stdout.trim(), 10)
  return Number.isFinite(n) ? n : null
}

/** Read a local file as text, or '' if missing. */
export const readLocal = (p) => {
  try {
    return fs.readFileSync(p, 'utf8')
  } catch {
    return ''
  }
}
