// Shared per-sandbox setup: unpack the committed source, install Rust, build macbox once.
// SPDX-License-Identifier: MIT OR Apache-2.0
import fs from 'fs'
import path from 'path'
import { CARGO_ENV, EVALS, HOME, MACBOX, SRC } from './common.mjs'

/**
 * @param box       Box
 * @param tarball   local path of `git archive --format=tar.gz <sha>`
 * @param evalsDir  local evals/ directory (lib + fixtures are uploaded)
 * @returns {ok, timings, notes, version}
 */
export async function setupSandbox(box, tarball, evalsDir) {
  const timings = {}
  const notes = []
  const t = async (k, fn) => {
    const t0 = Date.now()
    try {
      return await fn()
    } finally {
      timings[k] = Date.now() - t0
    }
  }

  await t('upload_source', async () => {
    await box.write(`${HOME}/src.tar.gz`, fs.readFileSync(tarball))
    await box.uploadDir(path.join(evalsDir, 'lib'), `${EVALS}/lib`)
    await box.uploadDir(path.join(evalsDir, 'fixtures'), `${EVALS}/fixtures`)
  })
  const x = await box.sh(`rm -rf ${SRC} && mkdir -p ${SRC} && tar -xzf ${HOME}/src.tar.gz -C ${SRC} && ls ${SRC}`)
  if (x.code !== 0) return { ok: false, timings, notes: ['source unpack failed'] }

  const rust = await t('rustup', () =>
    box.sh(
      `command -v cargo >/dev/null || (curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable > /tmp/rustup.log 2>&1); ${CARGO_ENV} cargo --version`,
      { timeoutMs: 600_000 },
    ),
  )
  if (rust.code !== 0) return { ok: false, timings, notes: ['rustup failed: ' + rust.stderr.slice(-300)] }
  notes.push(rust.stdout.trim())

  const build = await t('cargo_build_macbox_cli', () =>
    box.sh(`cd ${SRC} && ${CARGO_ENV} cargo build -p macbox-cli > /tmp/cargo-build.log 2>&1; rc=$?; tail -3 /tmp/cargo-build.log; exit $rc`, {
      timeoutMs: 2_400_000,
    }),
  )
  if (build.code !== 0) return { ok: false, timings, notes: ['cargo build failed: ' + build.stdout.slice(-800)] }

  await box.sh(`sudo ln -sf ${SRC}/target/debug/macbox ${MACBOX}`)
  const v = await box.sh(`${MACBOX} --version`)
  notes.push(`macbox --version: ${v.stdout.trim()}`)
  return { ok: v.code === 0, timings, notes, version: v.stdout.trim() }
}
