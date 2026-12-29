import assert from "node:assert/strict";
import { lstat, mkdtemp, readFile, rm, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import test from "node:test";

const sourcePath = new URL("./updater.ts", import.meta.url);
const nativeImport = /import \{([\s\S]*?)\} from "perry\/updater";/;

function armed(generation, restartCount = 0) {
  return JSON.stringify({
    prevExePath: "/app.prev",
    stagedAt: "2026-01-01T00:00:00.000Z",
    currentVersion: "1.0.0",
    targetVersion: "1.0.1",
    restartCount,
    state: "armed",
    generation,
  });
}

async function loadUpdater(overrides = {}) {
  let sentinel = overrides.sentinel ?? "";
  const timers = [];
  const clearedTimers = [];
  const exits = [];
  const exitHandlers = [];
  const errorHandlers = [];
  const clears = [];
  const writes = [];
  const native = {
    compareVersions: () => -1,
    verifyHash: () => 1,
    verifySignatureV2: () => 1,
    computeFileSha256: () => "",
    writeSentinel: (_path, payload) => {
      writes.push(payload);
      sentinel = payload;
      return overrides.writeResult ?? 1;
    },
    readSentinel: () => sentinel,
    clearSentinel: () => {
      clears.push(sentinel);
      if ((overrides.clearResult ?? 1) === 1) sentinel = "";
      return overrides.clearResult ?? 1;
    },
    getExePath: () => "/app",
    getSentinelPath: () => "/sentinel",
    installUpdate: () => overrides.installResult ?? 1,
    performRollback: () => overrides.rollbackResult ?? 1,
    relaunch: () => overrides.relaunchResult ?? 123,
    ...overrides.native,
  };

  const previous = {
    native: globalThis.__perryUpdaterNative,
    process: globalThis.process,
    setTimeout: globalThis.setTimeout,
    clearTimeout: globalThis.clearTimeout,
    fetch: globalThis.fetch,
  };
  globalThis.__perryUpdaterNative = native;
  Object.defineProperty(globalThis, "process", {
    configurable: true,
    value: {
      platform: "darwin",
      arch: "arm64",
      pid: 7,
      kill: overrides.kill,
      exit: (code) => exits.push(code),
      on: (event, callback) => {
        if (event === "exit") exitHandlers.push(callback);
        if (event === "uncaughtExceptionMonitor") errorHandlers.push(callback);
      },
    },
  });
  globalThis.setTimeout = (callback, ms) => {
    const timer = { callback, ms };
    timers.push(timer);
    return timer;
  };
  globalThis.clearTimeout = (timer) => clearedTimers.push(timer);

  const source = await readFile(sourcePath, "utf8");
  const transformed = source.replace(nativeImport, (_match, bindings) => {
    const destructuring = bindings.replace(
      /(\w+)\s+as\s+(\w+)/g,
      "$1: $2",
    );
    return `const {${destructuring}} = globalThis.__perryUpdaterNative;`;
  });
  const modulePath = join(tmpdir(), `updater-test-${Date.now()}-${Math.random()}.mts`);
  await writeFile(modulePath, transformed);
  const updater = await import(pathToFileURL(modulePath).href);

  return {
    updater,
    timers,
    clearedTimers,
    exits,
    exitHandlers,
    errorHandlers,
    clears,
    writes,
    native,
    get sentinel() {
      return sentinel;
    },
    set sentinel(value) {
      sentinel = value;
    },
    async restore() {
      await rm(modulePath, { force: true });
      globalThis.__perryUpdaterNative = previous.native;
      Object.defineProperty(globalThis, "process", { configurable: true, value: previous.process });
      globalThis.setTimeout = previous.setTimeout;
      globalThis.clearTimeout = previous.clearTimeout;
      globalThis.fetch = previous.fetch;
    },
  };
}

test("rollback failure preserves the sentinel and does not exit", async () => {
  const exe = join(tmpdir(), `updater-test-${Date.now()}-${Math.random()}`);
  await writeFile(`${exe}.prev`, "");
  const ctx = await loadUpdater({
    sentinel: armed("generation-1", 1),
    rollbackResult: 0,
    native: { getExePath: () => exe },
  });
  try {
    await assert.rejects(ctx.updater.initUpdater({ crashLoopThreshold: 2 }), /rollback failed/);
    assert.equal(ctx.sentinel, armed("generation-1", 1));
    assert.deepEqual(ctx.exits, []);
  } finally {
    await ctx.restore();
    await rm(`${exe}.prev`);
  }
});

test("a program without a backup starts and forgets the sentinel", async () => {
  const ctx = await loadUpdater({ sentinel: armed("generation-1", 1), rollbackResult: 0 });
  try {
    await ctx.updater.initUpdater({ crashLoopThreshold: 2 });
    assert.equal(ctx.sentinel, "");
    assert.deepEqual(ctx.exits, []);
  } finally {
    await ctx.restore();
  }
});

test("an update that ended before the installation never rolls back", async () => {
  const sentinel = JSON.stringify({ ...JSON.parse(armed("generation-1", 1)), sha256: "ab" });
  let rollbacks = 0;
  const ctx = await loadUpdater({
    sentinel,
    native: {
      computeFileSha256: (path) => (path === "/app.staged" ? "ab" : ""),
      performRollback: () => (rollbacks += 1),
    },
  });
  try {
    await ctx.updater.initUpdater({ crashLoopThreshold: 2 });
    assert.equal(ctx.sentinel, "");
    assert.equal(rollbacks, 0);
    assert.deepEqual(ctx.exits, []);
  } finally {
    await ctx.restore();
  }
});

test("a clear failure after rollback is reported and does not exit", async () => {
  const ctx = await loadUpdater({ sentinel: armed("generation-1", 1), clearResult: 0 });
  try {
    await assert.rejects(ctx.updater.initUpdater({ crashLoopThreshold: 2 }), /failed to clear sentinel/);
    assert.equal(ctx.sentinel, armed("generation-1", 1));
    assert.deepEqual(ctx.exits, []);
  } finally {
    await ctx.restore();
  }
});

test("only a start whose process ended without clearing the sentinel is a crash", async () => {
  const sentinel = JSON.stringify({ ...JSON.parse(armed("generation-1", 1)), pid: 5 });
  const ended = () => {
    throw Object.assign(new Error("kill ESRCH"), { code: "ESRCH" });
  };
  for (const [kill, rollbacks] of [
    [() => true, 0],
    [(ctx) => { ctx.sentinel = ""; ended(); }, 0],
    [ended, 1],
  ]) {
    let done = 0;
    const ctx = await loadUpdater({
      sentinel,
      kill: () => kill(ctx),
      native: { performRollback: () => (done += 1) },
    });
    try {
      await ctx.updater.initUpdater({ crashLoopThreshold: 2 });
      assert.equal(done, rollbacks);
    } finally {
      await ctx.restore();
    }
  }
});

test("a process counts its start once, also under the number of the one before", async () => {
  const count = async (sentinel, starts) => {
    const ctx = await loadUpdater({ sentinel, kill: () => true });
    try {
      for (let i = 0; i < starts; i++) await ctx.updater.initUpdater({ crashLoopThreshold: 3 });
      const { restartCount } = JSON.parse(ctx.sentinel);
      ctx.exitHandlers.at(-1)(0);
      assert.equal(ctx.sentinel, "");
      return restartCount;
    } finally {
      await ctx.restore();
    }
  };
  // 7 is the number of the process that `loadUpdater` plays.
  const inContainer = JSON.stringify({ ...JSON.parse(armed("generation-1", 1)), pid: 7 });
  assert.equal(await count(inContainer, 1), 2);
  assert.equal(await count(armed("generation-1"), 2), 1);
});

test("a second download of the installed version is no unfinished update", async () => {
  const sentinel = JSON.stringify({ ...JSON.parse(armed("generation-1")), sha256: "ab" });
  const ctx = await loadUpdater({ sentinel, native: { computeFileSha256: () => "ab" } });
  try {
    await ctx.updater.initUpdater();
    assert.equal(JSON.parse(ctx.sentinel).restartCount, 1);
  } finally {
    await ctx.restore();
  }
});

test("a second copy's failed download keeps the update that the first one checked", async () => {
  const dir = await mkdtemp(join(tmpdir(), "updater-test-"));
  const exe = join(dir, "app");
  await writeFile(`${exe}.staged`, "new");
  const ctx = await loadUpdater({ native: { getExePath: () => exe } });
  const asset = { url: "https://example.test/app", sha256: "x", signature: "x", size: 3 };
  const manifest = {
    schemaVersion: 2, version: "1.0.1", notes: "", platforms: { "darwin-aarch64": asset },
  };
  try {
    globalThis.fetch = async (url) =>
      new Response(url.endsWith("app") ? "ne" : JSON.stringify(manifest));
    const update = await ctx.updater.checkForUpdate({
      manifestUrl: "https://example.test/manifest.json",
      publicKey: "key",
      currentVersion: "1.0.0",
    });
    await assert.rejects(update.download(), /has 2 bytes/);
    assert.equal(await readFile(`${exe}.staged`, "utf8"), "new");
  } finally {
    await ctx.restore();
    await rm(dir, { recursive: true });
  }
});

test("an update that another copy installs during the check is started", async () => {
  const hashes = ["old", "x", "x"];
  const ctx = await loadUpdater({
    native: {
      getExePath: () => join(tmpdir(), "updater-test-app"),
      computeFileSha256: (path) => (path.endsWith(".staged") ? "" : hashes.shift()),
      verifyHash: (path) => (path.endsWith(".staged") ? 0 : 1),
    },
  });
  try {
    const asset = { url: "https://example.test/app", sha256: "x", signature: "x", size: 1 };
    const platforms = { "darwin-aarch64": asset };
    globalThis.fetch = async () =>
      new Response(JSON.stringify({ schemaVersion: 2, version: "1.0.1", notes: "", platforms }));
    const update = await ctx.updater.checkForUpdate({
      manifestUrl: "https://example.test/manifest.json",
      publicKey: "key",
      currentVersion: "1.0.0",
    });
    // `exit` returns in this test.
    await update.installAndRelaunch().catch(() => {});
    assert.deepEqual(ctx.exits.slice(0, 1), [0]);
  } finally {
    await ctx.restore();
  }
});

test("a download never writes through a link", async () => {
  const dir = await mkdtemp(join(tmpdir(), "updater-test-"));
  const exe = join(dir, "app");
  await writeFile(join(dir, "other"), "other");
  await symlink(join(dir, "other"), `${exe}.staged.7.tmp`);
  const ctx = await loadUpdater({ native: { getExePath: () => exe } });
  const asset = { url: "https://example.test/app", sha256: "x", signature: "x", size: 3 };
  const manifest = {
    schemaVersion: 2, version: "1.0.1", notes: "", platforms: { "darwin-aarch64": asset },
  };
  try {
    globalThis.fetch = async (url) =>
      new Response(url.endsWith("app") ? "new" : JSON.stringify(manifest));
    const update = await ctx.updater.checkForUpdate({
      manifestUrl: "https://example.test/manifest.json",
      publicKey: "key",
      currentVersion: "1.0.0",
    });
    await update.download();
    assert.equal(await readFile(join(dir, "other"), "utf8"), "other");
    assert.equal(await readFile(`${exe}.staged`, "utf8"), "new");
    assert.ok((await lstat(`${exe}.staged`)).isFile());
  } finally {
    await ctx.restore();
    await rm(dir, { recursive: true });
  }
});

test("a stale health timer cannot clear a newer generation", async () => {
  const ctx = await loadUpdater({ sentinel: armed("generation-1") });
  try {
    await ctx.updater.initUpdater({ crashLoopThreshold: 3, healthCheckMs: 10 });
    const oldTimer = ctx.timers.at(-1);
    ctx.sentinel = armed("generation-2");
    oldTimer.callback();
    assert.equal(ctx.sentinel, armed("generation-2"));
  } finally {
    await ctx.restore();
  }
});

test("a stale exit hook cannot clear a newer generation", async () => {
  const ctx = await loadUpdater({ sentinel: armed("generation-1") });
  try {
    await ctx.updater.initUpdater({ crashLoopThreshold: 3 });
    const oldExitHook = ctx.exitHandlers.at(-1);
    ctx.sentinel = armed("generation-2");
    oldExitHook();
    assert.equal(ctx.sentinel, armed("generation-2"));
  } finally {
    await ctx.restore();
  }
});

test("only an uncaught error that ends the program counts as a crash", async () => {
  for (const [code, cleared] of [[0, true], [1, false]]) {
    const ctx = await loadUpdater({ sentinel: armed("generation-1") });
    try {
      await ctx.updater.initUpdater({ crashLoopThreshold: 3 });
      ctx.errorHandlers.at(-1)();
      ctx.exitHandlers.at(-1)(code);
      assert.equal(ctx.sentinel === "", cleared, `exit code ${code}`);
    } finally {
      await ctx.restore();
    }
  }
});

test("a new install invalidates callbacks from the previous generation", async () => {
  const ctx = await loadUpdater({
    sentinel: armed("generation-1"),
    relaunchResult: -1,
    rollbackResult: 0,
    native: { getExePath: () => join(tmpdir(), "updater-test-app") },
  });
  try {
    await ctx.updater.initUpdater({ crashLoopThreshold: 3 });
    const oldTimer = ctx.timers.at(-1);
    globalThis.fetch = async () => ({
      ok: true,
      json: async () => ({
        schemaVersion: 2,
        version: "1.0.1",
        notes: "",
        platforms: {
          "darwin-aarch64": { url: "https://example.test/app", sha256: "x", signature: "x", size: 1 },
        },
      }),
    });
    const update = await ctx.updater.checkForUpdate({
      manifestUrl: "https://example.test/manifest.json",
      publicKey: "key",
      currentVersion: "1.0.0",
    });
    await assert.rejects(update.installAndRelaunch(), /relaunch failed/);
    const installedSentinel = ctx.sentinel;
    oldTimer.callback();
    assert.equal(ctx.sentinel, installedSentinel);
    assert.ok(ctx.clearedTimers.includes(oldTimer));
  } finally {
    await ctx.restore();
  }
});

test("a manifest needs version 2 and the size of the program", async () => {
  const ctx = await loadUpdater();
  const check = (schemaVersion, size) => {
    const asset = { url: "https://example.test/app", sha256: "x", signature: "x", size };
    const platforms = { "darwin-aarch64": asset };
    const manifest = { schemaVersion, version: "1.0.1", notes: "", platforms };
    globalThis.fetch = async () => ({ ok: true, json: async () => manifest });
    return ctx.updater.checkForUpdate({
      manifestUrl: "https://example.test/manifest.json",
      publicKey: "key",
      currentVersion: "1.0.0",
    });
  };
  try {
    assert.equal((await check(2, 1024 ** 3)).version, "1.0.1");
    for (const version of [undefined, 1, 3, "2"]) {
      await assert.rejects(check(version, 1), /must have schemaVersion 2/);
    }
    for (const size of [undefined, null, 0, -1, 1.5, "5", 1024 ** 3 + 1]) {
      await assert.rejects(check(2, size), /must state the size/);
    }
  } finally {
    await ctx.restore();
  }
});

test("markHealthy is idempotent and cancels its active timer", async () => {
  const ctx = await loadUpdater({ sentinel: armed("generation-1") });
  try {
    await ctx.updater.initUpdater({ crashLoopThreshold: 3 });
    const timer = ctx.timers.at(-1);
    ctx.updater.markHealthy();
    ctx.updater.markHealthy();
    assert.equal(ctx.sentinel, "");
    assert.ok(ctx.clearedTimers.includes(timer));
  } finally {
    await ctx.restore();
  }
});
