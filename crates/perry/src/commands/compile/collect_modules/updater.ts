// The TypeScript half of `perry/updater`: `native_esm_namespace.rs` compiles this
// file into a program that uses one of its functions. The names imported below
// are the native half. Public types are declared in types/perry/updater too.

import * as fs from "node:fs";
import {
  compareVersions,
  verifyHash,
  verifySignatureV2,
  computeFileSha256,
  writeSentinel,
  readSentinel,
  clearSentinel,
  getExePath,
  getSentinelPath,
  installUpdate as nativeInstallUpdate,
  performRollback as nativePerformRollback,
  relaunch as nativeRelaunch,
} from "perry/updater";

// ---------------------------------------------------------------------------
// Public types
// ---------------------------------------------------------------------------

export interface PlatformAsset {
  url: string;
  sha256: string;
  signature: string;
  /** Bytes. The download has to have exactly this many. */
  size: number;
}

/** A program is far smaller, and a wrong manifest must not fill the disk. */
const MAX_PROGRAM_BYTES = 1024 ** 3;

export interface UpdateManifest {
  schemaVersion: number;
  version: string;
  pubDate: string;
  notes: string;
  platforms: { [target: string]: PlatformAsset };
}

export interface Update {
  /** Target version offered by the manifest. */
  version: string;
  /** Release notes (Markdown). */
  notes: string;
  /** Asset metadata for the current platform. */
  asset: PlatformAsset;
  /** Where the staged binary will be written before install. */
  stagedPath: string;
  /** Final target where the running exe lives. */
  targetPath: string;
  /** Download the binary, verifying hash + signature. */
  download(onProgress?: (downloaded: number, total: number) => void): Promise<void>;
  /** Atomically replace the running exe and relaunch detached. Calls process.exit. */
  installAndRelaunch(): Promise<never>;
}

export interface UpdaterOptions {
  /** `https://` address of the manifest; `http://` only on this computer. */
  manifestUrl: string;
  /** Base64-encoded Ed25519 public key (32 bytes raw). */
  publicKey: string;
  /** Currently-installed version (semver). */
  currentVersion: string;
}

export interface InitOptions {
  /** Auto-rollback after a crash-loop. Default: true. */
  autoRollback?: boolean;
  /** Time after which a fresh install is considered "healthy" and the sentinel is cleared. Default: 60_000 ms. */
  healthCheckMs?: number;
  /** Restart count threshold past which we treat the new version as broken. Default: 2. */
  crashLoopThreshold?: number;
}

// ---------------------------------------------------------------------------
// Platform key
// ---------------------------------------------------------------------------

/**
 * Without HTTPS, somebody on the network can hide an update: the signature
 * protects the program, not the answer "there is nothing newer".
 */
function assertSecureUrl(url: string, kind: "manifest" | "asset"): void {
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    throw new Error(`updater: ${kind} URL is not a valid URL: ${url}`);
  }
  if (parsed.protocol === "https:") return;
  if (parsed.protocol === "http:") {
    const host = parsed.hostname.toLowerCase();
    // IPv6 hostnames in URL.hostname include the brackets stripped.
    const isLoopback =
      host === "localhost" ||
      host === "127.0.0.1" ||
      host === "::1" ||
      host === "[::1]";
    if (isLoopback) return;
    throw new Error(
      `updater: ${kind} URL must use https:// (got http://${parsed.hostname}). ` +
      `Loopback (127.0.0.1, ::1, localhost) is allowed for local testing.`,
    );
  }
  throw new Error(
    `updater: ${kind} URL must use https:// (got ${parsed.protocol}//).`,
  );
}

/**
 * `fetch` that checks the address of every redirect before it is requested.
 * Following them inside `fetch` would show only the last one.
 */
async function fetchSecure(url: string, kind: "manifest" | "asset"): Promise<Response> {
  for (let requests = 0; requests < 20; requests++) {
    assertSecureUrl(url, kind);
    const res = await fetch(url, { redirect: "manual" });
    const location = res.status >= 300 && res.status < 400 ? res.headers.get("location") : null;
    if (location === null) return res;
    url = new URL(location, url).href;
  }
  throw new Error(`updater: too many redirects for the ${kind}`);
}

function platformKey(): string {
  // os.platform() returns "darwin" / "linux" / "win32"; os.arch() returns
  // "x64" / "arm64" / "ia32". Manifest uses canonical Rust-style triples.
  const platform = (globalThis as any).process?.platform ?? "";
  const arch = (globalThis as any).process?.arch ?? "";
  const os =
    platform === "darwin" ? "darwin" :
    platform === "win32" ? "windows" :
    "linux";
  const a =
    arch === "arm64" ? "aarch64" :
    arch === "x64" ? "x86_64" :
    arch === "ia32" ? "i686" :
    arch;
  return `${os}-${a}`;
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/**
 * Fetch the manifest, compare against `currentVersion`, and return an
 * `Update` handle if a newer version is available for this platform.
 * Returns null when up to date or no asset is published for this platform.
 */
export async function checkForUpdate(opts: UpdaterOptions): Promise<Update | null> {
  const res = await fetchSecure(opts.manifestUrl, "manifest");
  if (!res.ok) {
    throw new Error(`updater: manifest fetch failed: ${res.status}`);
  }
  const manifest = (await res.json()) as UpdateManifest;

  if (manifest.schemaVersion !== 2) {
    throw new Error(
      `updater: the manifest must have schemaVersion 2 (got ${manifest.schemaVersion}). ` +
      `Sign the update with "perry updater sign", which signs for version 2.`,
    );
  }

  const cmp = compareVersions(opts.currentVersion, manifest.version);
  if (cmp === -2) throw new Error(`updater: invalid version string`);
  if (cmp >= 0) return null; // up to date or downgrade — never offered

  const key = platformKey();
  const asset = manifest.platforms[key];
  if (!asset) return null;
  if (!Number.isInteger(asset.size) || asset.size <= 0 || asset.size > MAX_PROGRAM_BYTES) {
    throw new Error(
      `updater: the manifest must state the size of the program as a whole number from 1 ` +
      `to ${MAX_PROGRAM_BYTES} (got ${asset.size})`,
    );
  }

  const targetPath = getExePath();
  const stagedPath = `${targetPath}.staged`;
  const verify = (path: string) =>
    verifyAsset(path, asset, opts.publicKey, manifest.version);

  return {
    version: manifest.version,
    notes: manifest.notes,
    asset,
    stagedPath,
    targetPath,
    async download(onProgress) {
      await downloadAndVerify(asset, stagedPath, verify, onProgress);
    },
    async installAndRelaunch() {
      assertMayReplace(stagedPath);
      // Another copy of this program may install the same version at any time.
      const installed = () => computeFileSha256(targetPath) === asset.sha256.toLowerCase();
      if (!installed()) {
        try {
          // The staged file may be missing, or not what `download` checked.
          verify(stagedPath);
        } catch (error) {
          if (!installed()) throw error;
        }
      }
      if (installed()) {
        verify(targetPath);
        fs.rmSync(stagedPath, { force: true });
        startAndExit(targetPath);
      }
      await applyAndRelaunch(
        stagedPath,
        targetPath,
        opts.currentVersion,
        manifest.version,
        asset.sha256.toLowerCase(),
      );
      // applyAndRelaunch never returns — process.exit() inside.
      throw new Error("unreachable");
    },
  };
}

/**
 * Boot-time hook: detect failed prior installs and roll back if the new
 * version appears to be crash-looping. Call this near the top of `main()`,
 * right after process initialization.
 *
 * Lifecycle:
 *  - No sentinel:       first boot or clean state → no-op.
 *  - Sentinel "armed":  we are the new version; increment restart count,
 *                       arm a `healthCheckMs` timer to clear the sentinel
 *                       once we look healthy, and register a graceful-exit
 *                       hook so a quick close-and-reopen pattern doesn't
 *                       look like a crash loop.
 *  - Sentinel armed and `restartCount >= crashLoopThreshold`:
 *                       crash loop detected → roll back, clear the captured
 *                       sentinel, and exit only if both operations succeed.
 *                       A failed rollback leaves the sentinel for recovery.
 *
 * The graceful-exit hook is the difference between "user closed the app
 * within 60s" (legitimate, shouldn't bump the count) and "the new version
 * crashed during boot" (should). Without it, short-lived apps and CLIs
 * would false-positive their way into a rollback after two clean
 * close-and-reopen cycles.
 */
export async function initUpdater(options: InitOptions = {}): Promise<void> {
  const autoRollback = options.autoRollback ?? true;
  const healthCheckMs = options.healthCheckMs ?? 60_000;
  const threshold = options.crashLoopThreshold ?? 2;

  // A second initialization (or a disabled re-initialization) supersedes any
  // callbacks registered by the previous generation. Exit hooks cannot be
  // reliably removed on every target, so they also carry this validity bit.
  invalidateActiveLifecycle();
  removeLeftovers(getExePath());

  if (!autoRollback) return;

  const sentinelPath = getSentinelPath();
  const raw = readSentinel(sentinelPath);
  if (!raw) return;

  let state: SentinelPayload;
  try {
    state = JSON.parse(raw) as SentinelPayload;
  } catch {
    // Malformed sentinel — clear it so we don't retry forever.
    clearSentinelOrThrow(sentinelPath, "malformed sentinel");
    return;
  }

  if (state.state !== "armed") return;

  // The update ended between the sentinel and the installation: this is still
  // the old version, and a backup beside it is older yet.
  const target = getExePath();
  if (
    state.sha256 &&
    computeFileSha256(`${target}.staged`) === state.sha256 &&
    // A second copy may have downloaded it again after the installation.
    computeFileSha256(target) !== state.sha256
  ) {
    clearSentinelIfCurrentOrThrow(sentinelPath, raw, "of an unfinished update");
    return;
  }

  // A second copy of a program that runs is not a restart after a crash, and
  // the first copy watches over the sentinel. Read again: that copy may have
  // ended well, and cleared it, since the first read.
  // This process's own number is of no other copy: a container gives each start
  // the same one. A second call in one start does not count again.
  const pid = (globalThis as any).process?.pid;
  if (state.pid !== pid || !startCounted) {
    if (
      state.pid && state.pid !== pid &&
      (isRunning(state.pid) || readSentinel(sentinelPath) !== raw)
    ) return;
    state.pid = pid;
    state.restartCount = (state.restartCount ?? 0) + 1;
    startCounted = true;
  }

  if (state.restartCount >= threshold) {
    // Crash loop — roll back and bail.
    // Do not clear or exit when rollback fails: the armed sentinel is the
    // recoverable evidence needed for a later/manual retry. Exiting here
    // would merely recreate the crash loop without restoring the old binary.
    if (nativePerformRollback(target) !== 1) {
      if (!fs.existsSync(`${target}.prev`)) {
        // Nothing to go back to, as after a rollback that ended before it
        // cleared the sentinel. Failing at every start would help nobody.
        clearSentinelIfCurrentOrThrow(sentinelPath, raw, "without a backup");
        return;
      }
      throw new Error("updater: rollback failed; sentinel retained for recovery");
    }
    clearSentinelIfCurrentOrThrow(sentinelPath, raw, "after rollback");
    (globalThis as any).process?.exit?.(0);
    return;
  }

  // Persist the bumped count, then arm the two paths that can clear the
  // sentinel without triggering a rollback on the next boot:
  //  1. Health-check timer fires after a quiet window — the new version
  //     stayed alive long enough that we trust it.
  //  2. The user gracefully exits before the timer fires — close-and-reopen
  //     is a normal pattern for CLIs and quick-launch GUIs and shouldn't
  //     count toward crash-loop detection.
  // Older sentinels did not include a generation. Upgrade them while writing
  // the bumped restart count so their callbacks get the same protection.
  state.generation = validGeneration(state.generation)
    ? state.generation
    : nextGeneration();
  const capturedSentinel = JSON.stringify(state);
  if (writeSentinel(sentinelPath, capturedSentinel) !== 1) {
    throw new Error("updater: failed to persist crash-loop sentinel");
  }

  const lifecycle: ActiveLifecycle = {
    sentinelPath,
    capturedSentinel,
    active: true,
    timer: undefined,
  };
  activeLifecycle = lifecycle;
  lifecycle.timer = setTimeout(() => {
    clearLifecycleQuietly(lifecycle, "health check");
  }, healthCheckMs);
  // A program that is done exits now, and the exit hook clears the sentinel.
  (lifecycle.timer as any)?.unref?.();

  // Register a graceful-exit hook if `process.on` is wired in this build.
  // The check keeps initUpdater portable across UI / CLI / minimal targets
  // — if the runtime doesn't expose process events, the timer is the only
  // path and the user can call `markHealthy()` explicitly instead.
  const proc = (globalThis as any).process;
  if (proc && typeof proc.on === "function") {
    // "exit" also comes after an uncaught error, which is a crash unless the
    // program handled it and went on to a normal end.
    let failed = false;
    proc.on("uncaughtExceptionMonitor", () => { failed = true; });
    proc.on("exit", (code: number) => {
      if (!failed || code === 0) clearLifecycleQuietly(lifecycle, "graceful exit");
    });
  }
}

/**
 * Explicitly mark the running version as healthy and clear its owned
 * sentinel. Calling this after the sentinel was already cleared is a no-op.
 *
 * `initUpdater` already arms a timer + a graceful-exit hook, so most apps
 * never need to call this. Reach for it when:
 *
 *  - Your app passes its own integrity check earlier than the 60s default
 *    timer (e.g. a successful login, a database migration completed).
 *  - You're on a runtime where `process.on('exit', ...)` isn't wired,
 *    and you want to clear the sentinel on your own shutdown path.
 *  - You're writing a UI app and prefer to call this from `onTerminate`
 *    rather than relying on the generic exit hook.
 */
export function markHealthy(): void {
  const lifecycle = activeLifecycle;
  if (lifecycle?.active) {
    clearLifecycleOrThrow(lifecycle, "markHealthy");
  }
  // No owned lifecycle is also a successful no-op. In particular, an old
  // process must not guess that a sentinel created by a newer install is its
  // own merely because markHealthy was invoked late.
}

// ---------------------------------------------------------------------------
// Internals
// ---------------------------------------------------------------------------

interface SentinelPayload {
  prevExePath: string;
  stagedAt: string;
  currentVersion: string;
  targetVersion: string;
  /** Hash of the new version. Older sentinels have none. */
  sha256?: string;
  restartCount: number;
  /** The process of the last start that was counted. */
  pid?: number;
  state: "installing" | "armed";
  /** Opaque install nonce used to reject stale timer and exit callbacks. */
  generation?: string;
}

interface ActiveLifecycle {
  sentinelPath: string;
  /** Exact on-disk payload this process is allowed to clear. */
  capturedSentinel: string;
  active: boolean;
  timer: ReturnType<typeof setTimeout> | undefined;
}

let activeLifecycle: ActiveLifecycle | undefined;
let generationCounter = 0;
/** Whether this process counted its own start in the sentinel. */
let startCounted = false;

function nextGeneration(): string {
  generationCounter += 1;
  return `${Date.now().toString(36)}-${generationCounter.toString(36)}-${Math.random().toString(36).slice(2)}`;
}

function validGeneration(value: unknown): value is string {
  return typeof value === "string" && value.length > 0;
}

function invalidateActiveLifecycle(): void {
  const lifecycle = activeLifecycle;
  if (!lifecycle) return;
  lifecycle.active = false;
  if (lifecycle.timer !== undefined) clearTimeout(lifecycle.timer);
  activeLifecycle = undefined;
}

/**
 * Compare-and-clear the exact sentinel captured by this lifecycle. This
 * prevents an old timer/exit hook from deleting a newer install's sentinel.
 */
function clearSentinelIfCurrentOrThrow(
  sentinelPath: string,
  expected: string,
  context: string,
): boolean {
  if (readSentinel(sentinelPath) !== expected) return false;
  clearSentinelOrThrow(sentinelPath, context);
  return true;
}

function clearSentinelOrThrow(sentinelPath: string, context: string): void {
  if (clearSentinel(sentinelPath) !== 1) {
    throw new Error(`updater: failed to clear sentinel ${context}`);
  }
}

function clearLifecycleOrThrow(lifecycle: ActiveLifecycle, context: string): void {
  if (!lifecycle.active || activeLifecycle !== lifecycle) return;
  clearSentinelIfCurrentOrThrow(
    lifecycle.sentinelPath,
    lifecycle.capturedSentinel,
    context,
  );
  // A different generation owns the file now, so this lifecycle must never
  // attempt to clear it again. A clear failure intentionally stays active so
  // markHealthy can retry and the sentinel remains recoverable.
  invalidateActiveLifecycle();
}

function clearLifecycleQuietly(lifecycle: ActiveLifecycle, context: string): void {
  try {
    clearLifecycleOrThrow(lifecycle, context);
  } catch (error) {
    // Throwing from a timer or exit hook can turn a healthy process into the
    // very crash loop this sentinel is meant to diagnose. Keep the sentinel
    // for recovery and report the failed cleanup instead.
    (globalThis as any).console?.error?.("updater:", error);
  }
}

function isRunning(pid: number): boolean {
  try {
    (globalThis as any).process.kill(pid, 0);
    return true;
  } catch (error) {
    return (error as any).code === "EPERM";
  }
}

/** Each process has its own, or two copies would write into one file. */
function temporaryPath(stagedPath: string): string {
  return `${stagedPath}.${(globalThis as any).process?.pid}.tmp`;
}

/** A new file, never one that is there already or the target of a link. */
function createFile(path: string): number {
  fs.rmSync(path, { force: true });
  return fs.openSync(path, "wx");
}

/** Directory and name of a path that the system returned. */
function splitPath(path: string): [string, string] {
  const cut = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")) + 1;
  return [path.slice(0, cut), path.slice(cut)];
}

/**
 * Delete what an earlier process could not: on Windows a replaced program that
 * was still running, and everywhere the download of a process that was ended.
 */
function removeLeftovers(targetPath: string): void {
  const [dir, name] = splitPath(targetPath);
  try {
    for (const entry of fs.readdirSync(dir)) {
      if (!entry.startsWith(name)) continue;
      const rest = entry.slice(name.length);
      const download = /^\.staged\.(\d+)\.tmp$/.exec(rest);
      const old = download ? !isRunning(Number(download[1])) : /^(\.prev)?\.replaced-\d+-\d+$/.test(rest);
      if (!old) continue;
      try {
        fs.rmSync(dir + entry, { force: true });
      } catch {
        // It still runs. A later start deletes it.
      }
    }
  } catch {
    // A directory that cannot be listed must not stop the program.
  }
}

/** Throws when this user may not write beside the program. */
function assertMayReplace(stagedPath: string): void {
  const probe = temporaryPath(stagedPath);
  try {
    fs.closeSync(createFile(probe));
    fs.rmSync(probe, { force: true });
  } catch (error) {
    if (!["EACCES", "EPERM", "EROFS"].includes((error as any).code)) throw error;
    throw new Error(
      `updater: no permission to write in ${splitPath(stagedPath)[0]}, so the program cannot ` +
      `replace itself. Install the new version with the program's installer, or move the ` +
      `program to a folder that belongs to the user.`,
    );
  }
}

async function downloadAndVerify(
  asset: PlatformAsset,
  stagedPath: string,
  verify: (path: string) => void,
  onProgress?: (downloaded: number, total: number) => void,
): Promise<void> {
  // A staged file stays until this download replaces it: another copy of the
  // program may be about to install it, and installs only what it checked.
  assertMayReplace(stagedPath);
  const res = await fetchSecure(asset.url, "asset");
  if (!res.ok) {
    throw new Error(`updater: download failed: ${res.status}`);
  }

  // Only a file that passed every check gets the name that is installed.
  const tmp = temporaryPath(stagedPath);
  try {
    const received = await writeBody(res, tmp, asset.size);
    if (onProgress) onProgress(received, asset.size);
    verify(tmp);
    fs.renameSync(tmp, stagedPath);
  } catch (error) {
    fs.rmSync(tmp, { force: true });
    throw error;
  }
}

/** Writes the answer to `path`, and stops at the first byte beyond `size`. */
async function writeBody(res: Response, path: string, size: number): Promise<number> {
  const reader = res.body!.getReader();
  const file = createFile(path);
  let received = 0;
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      received += value.byteLength;
      if (received > size) {
        reader.cancel().catch(() => {});
        throw new Error(`updater: the download is longer than the ${size} bytes of the manifest`);
      }
      let written = 0;
      while (written < value.byteLength) written += fs.writeSync(file, value, written);
    }
  } finally {
    fs.closeSync(file);
  }
  if (received < size) {
    throw new Error(`updater: the download has ${received} bytes, and the manifest states ${size}`);
  }
  return received;
}

/** Throws unless `path` is the signed program of `version`. */
function verifyAsset(
  path: string,
  asset: PlatformAsset,
  publicKey: string,
  version: string,
): void {
  if (verifyHash(path, asset.sha256) !== 1) {
    const actual = computeFileSha256(path) || "no file";
    throw new Error(`updater: SHA-256 mismatch — expected ${asset.sha256}, got ${actual}`);
  }
  if (verifySignatureV2(path, asset.signature, publicKey, version) !== 1) {
    throw new Error("updater: Ed25519 signature verification failed");
  }
}

async function applyAndRelaunch(
  stagedPath: string,
  targetPath: string,
  currentVersion: string,
  targetVersion: string,
  sha256: string,
): Promise<void> {
  // This process may have booted the previous installation and armed timer or
  // exit callbacks. Invalidate them before publishing the new generation.
  invalidateActiveLifecycle();

  const sentinelPath = getSentinelPath();
  const prevPath = `${targetPath}.prev`;

  // Arm the sentinel BEFORE we touch the binary. If the install crashes
  // partway, the next boot will see the sentinel and either retry health
  // check or roll back.
  const sentinel: SentinelPayload = {
    prevExePath: prevPath,
    stagedAt: new Date().toISOString(),
    currentVersion,
    targetVersion,
    sha256,
    restartCount: 0,
    state: "armed",
    generation: nextGeneration(),
  };
  const serializedSentinel = JSON.stringify(sentinel);
  if (writeSentinel(sentinelPath, serializedSentinel) !== 1) {
    throw new Error("updater: failed to write sentinel");
  }

  // Another copy may have used the staged file in the meantime.
  if (
    nativeInstallUpdate(stagedPath, targetPath) !== 1 &&
    computeFileSha256(targetPath) !== sha256
  ) {
    clearSentinelIfCurrentOrThrow(sentinelPath, serializedSentinel, "after install failure");
    throw new Error("updater: install failed; the old version is still in place");
  }

  startAndExit(targetPath, () => {
    // The system refuses a program for another computer, and on Windows a
    // virus scanner may have taken the file away.
    if (nativePerformRollback(targetPath) !== 1) return false;
    clearSentinelIfCurrentOrThrow(sentinelPath, serializedSentinel, "after rollback");
    return true;
  });
}

function startAndExit(targetPath: string, goBack: () => boolean = () => false): void {
  if (nativeRelaunch(targetPath) < 0) {
    throw new Error(
      goBack()
        ? "updater: the new version does not start; the old version is back"
        : "updater: relaunch failed (install committed; restart manually)",
    );
  }
  (globalThis as any).process?.exit?.(0);
}
