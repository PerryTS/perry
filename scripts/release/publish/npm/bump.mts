/**
 * @file Perry version source. Replaces a manifest-edit bump step (which edits a
 *   CHANGELOG.md section + version field) with Perry's STOP-conditions check:
 *   the workspace version in Cargo.toml MUST agree with CLAUDE.md's Current
 *   Version line, the vX.Y.Z tag MUST NOT already exist, and the version MUST
 *   have release-note entries — its own archive `changelog/vX.Y.Z/` when the
 *   fold already landed on the release branch, or the pending queue
 *   `changelog.d/` when it has not. These are the same gates
 *   release-packages.yml's preflight enforces — surfaced here so a local
 *   `publish:release` fails in seconds instead of after 40 min of CI builds.
 *
 *   Perry froze CHANGELOG.md at v0.5.1264; the bump never edits it. The bump
 *   commit (Cargo.toml + CLAUDE.md version line + changelog.d fragment) is
 *   landed on main by the existing flow before `publish:release` runs.
 */

import { existsSync, readdirSync, readFileSync } from 'node:fs'
import path from 'node:path'

import { CHANGELOG_D, rootPath } from '../constants.mts'
import { logger, runCapture } from '../shared.mts'

/** Read [workspace.package].version from Cargo.toml. */
export function readCargoVersion(cwd: string = rootPath): string | undefined {
  const cargo = path.join(cwd, 'Cargo.toml')
  if (!existsSync(cargo)) return undefined
  const text = readFileSync(cargo, 'utf8')
  let inSection = false
  for (const line of text.split(/\r?\n/)) {
    if (/^\[workspace\.package\]/.test(line)) {
      inSection = true
      continue
    }
    if (/^\[/.test(line)) inSection = false
    if (inSection && /^version\s*=/.test(line)) {
      const m = line.match(/"([^"]+)"/)
      return m ? m[1] : undefined
    }
  }
  return undefined
}

/**
 * True when a version has release-note entries to cut its notes from.
 *
 * Mirrors scripts/release/release_notes_source.sh: the version's own archive wins, so a
 * release folded on the release branch before its tag still passes, and the
 * pending queue is the pre-fold fallback. Entries are any `*.md` except
 * README.md (documentation) and HIGHLIGHTS.md (the summary printed above them).
 */
export function hasReleaseNotes(version: string, cwd: string = rootPath): boolean {
  const entries = (dir: string): boolean => {
    if (!existsSync(dir)) return false
    return readdirSync(dir).some(
      f => f.endsWith('.md') && f !== 'README.md' && f !== 'HIGHLIGHTS.md',
    )
  }
  if (entries(path.join(cwd, 'changelog', `v${version}`))) return true
  return entries(path.join(cwd, CHANGELOG_D))
}

/** True when the vX.Y.Z tag exists locally or on origin. */
export async function tagExists(version: string, cwd: string = rootPath): Promise<boolean> {
  const tag = `refs/tags/v${version}`
  const local = await runCapture('git', ['rev-parse', '-q', '--verify', tag], cwd)
  if (local.code === 0) return true
  const remote = await runCapture('git', ['ls-remote', '--tags', 'origin', tag], cwd)
  if (remote.code !== 0) {
    throw new Error(
      `could not query origin for ${tag} (git ls-remote exited ${remote.code})`,
    )
  }
  return remote.stdout.includes(tag)
}

export interface VersionGate {
  version: string
  ok: boolean
  /** Non-empty when ok is false — the human-readable stop reason(s). */
  reasons: string[]
}

/**
 * The Perry version gate. Mirrors release-packages.yml preflight's STOP
 * conditions. Returns { ok, reasons } so the pipeline fails fast with a
 * precise pointer.
 */
export async function checkVersionGate(cwd: string = rootPath): Promise<VersionGate> {
  const version = readCargoVersion(cwd)
  const reasons: string[] = []
  if (!version) {
    reasons.push('could not parse [workspace.package].version from Cargo.toml')
    return { version: '', ok: false, reasons }
  }
  try {
    if (await tagExists(version, cwd)) {
      reasons.push(
        `tag v${version} already exists — the version in Cargo.toml was already released. Land a version bump.`,
      )
    }
  } catch (err) {
    reasons.push(
      `${err instanceof Error ? err.message : String(err)} — refusing to assume the tag is absent.`,
    )
  }
  if (!hasReleaseNotes(version, cwd)) {
    reasons.push(
      `no release-note entries for v${version} — neither changelog/v${version}/ nor the pending queue in changelog.d/ has any; nothing to release.`,
    )
  }
  const ok = reasons.length === 0
  if (!ok) for (const r of reasons) logger.fail(r)
  return { version, ok, reasons }
}
