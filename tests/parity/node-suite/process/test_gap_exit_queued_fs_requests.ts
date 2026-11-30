// The end of the process performs the fs requests already queued, never their
// callbacks, and only the requests node queued before JS would run again: a
// promise-form writeFile/appendFile over one request (512 KiB), a `flush: true`
// write and a write from an iterable get their open, so the file exists and
// stays empty (a `w` open truncates it). A callback-form write of the same size
// lands whole, as does a write to a file descriptor (it has no open). Data node
// rejects (an iterable given to the callback form included) or an invalid or
// aborted signal never opens its file, while a signal aborted or a `flush` set
// after the call leaves the submitted request as it was. An uncaught exception
// or an unhandled rejection ends the process the same way as process.exit().
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { spawnSync } from "node:child_process";

const ROLE_ENV = "PERRY_EXIT_FS_ROLE";
const DIR_ENV = "PERRY_EXIT_FS_DIR";
const role = process.env[ROLE_ENV] ?? "";
const dir = process.env[DIR_ENV] ?? "";
const at = (name: string) => path.join(dir, name);
const big = "z".repeat(600000);

if (role === "exit") {
  fs.writeFileSync(at("iterable-write"), "OLD");
  fs.writeFileSync(at("iterable-append"), "OLD");
  fs.writeFileSync(at("invalid-data"), "OLD");
  fs.writeFileSync(at("aborted-big"), "OLD");
  fs.writeFileSync(at("callback-iterable"), "OLD");
  fs.writeFileSync(at("late-abort-append"), "OLD");
  fs.writeFileSync(at("next-only"), "OLD");
  fs.writeFileSync(at("invalid-signal-big"), "OLD");
  fs.writeFileSync(at("flush-set-later"), "OLD");
  fs.writeFileSync(at("flush-invalid"), "OLD");
  fs.writeFileSync(at("iterator-removed-later"), "OLD");
  fs.writeFileSync(at("mode-invalid"), "OLD");
  fs.writeFileSync(at("late-abort-write"), "OLD");
  fs.writeFileSync(at("mode-not-octal"), "OLD");
  fs.writeFileSync(at("flag-numeric-rdwr"), "OLD");
  fs.writeFileSync(at("mode-over-uint32"), "OLD");
  void fs.promises
    .writeFile(at("flag-numeric-rdwr"), ["X"], { flag: fs.constants.O_RDWR })
    .catch(() => {});
  const truncating = fs.constants.O_WRONLY | fs.constants.O_CREAT | fs.constants.O_TRUNC;
  void fs.promises.writeFile(at("flag-numeric-create"), ["X"], { flag: truncating }).catch(() => {});
  void fs.promises
    .writeFile(at("mode-over-uint32"), ["X"], { mode: "40000000000" } as any)
    .catch(() => {});
  fs.writeFileSync(at("mode-undefined"), "OLD");
  fs.writeFileSync(at("getter-aborts"), "OLD");
  fs.writeFile(at("flag-sync-append"), "X", { flush: true, flag: "as" }, () => {});
  fs.writeFile(at("flag-exclusive-alias"), "X", { flush: true, flag: "xw" }, () => {});
  void fs.promises.writeFile(at("mode-not-octal"), ["X"], { mode: "888" } as any).catch(() => {});
  fs.writeFile(at("mode-undefined"), "U", { mode: undefined }, () => {});
  const aborter = new AbortController();
  const aborting = {
    signal: aborter.signal,
    get flush() {
      aborter.abort();
      return false;
    },
  };
  fs.writeFile(at("getter-aborts"), "G", aborting, () => {});
  fs.writeFileSync(at("signal-aborted-undefined"), "OLD");
  const lateWrite = new AbortController();
  fs.writeFile(at("late-abort-write"), "W", { signal: lateWrite.signal }, () => {});
  lateWrite.abort();
  void fs.promises.writeFile(at("mode-null"), "M", { mode: null } as any).catch(() => {});
  void fs.promises
    .writeFile(at("signal-aborted-undefined"), ["x"], { signal: { aborted: undefined } } as any)
    .catch(() => {});
  fs.writeFileSync(at("flag-read-only"), "OLD");
  void fs.promises.writeFile(at("mode-invalid"), ["x"], { mode: "invalid" } as any).catch(() => {});
  void fs.promises.writeFile(at("flag-read-only"), ["x"], { flag: "r" }).catch(() => {});
  const source: { [Symbol.iterator]?: () => Iterator<string> } = {
    [Symbol.iterator]: () => ["x"][Symbol.iterator](),
  };
  void fs.promises.writeFile(at("iterator-removed-later"), source as any).catch(() => {});
  source[Symbol.iterator] = undefined;
  fs.writeFileSync(at("signal-shaped"), "OLD");
  try {
    fs.writeFile(at("flush-invalid"), "small", { flush: 1 } as any, () => {});
  } catch {}
  fs.appendFile(at("signal-shaped"), "X", { signal: { aborted: false } } as any, () => {});
  const later: { flush: boolean } = { flush: false };
  fs.writeFile(at("flush-set-later"), "L", later, () => {});
  later.flush = true;
  void fs.promises
    .writeFile(at("invalid-signal-big"), big, { signal: 42 } as any)
    .catch(() => {});
  const late = new AbortController();
  fs.appendFile(at("late-abort-append"), "X", { signal: late.signal }, () => {});
  late.abort();
  void fs.promises
    .writeFile(at("next-only"), { next: () => ({ done: true }) } as any)
    .catch(() => {});
  fs.writeFile(fs.openSync(at("fd-flush"), "w"), "F", { flush: true }, () => {});
  try {
    fs.writeFile(at("callback-iterable"), ["x"] as any, () => {});
  } catch {}
  void fs.promises.writeFile(at("promise-write-big"), big);
  void fs.promises.appendFile(at("promise-append-big"), big);
  void fs.promises.writeFile(at("promise-write-one-request"), "y".repeat(512 * 1024));
  void fs.promises.writeFile(at("promise-buffer-big"), Buffer.alloc(600000, 1));
  fs.writeFile(at("callback-write-big"), big, () => {});
  void fs.promises.writeFile(at("iterable-write"), ["x"]);
  void fs.promises.appendFile(at("iterable-append"), ["x"] as any).catch(() => {});
  void fs.promises.writeFile(at("promise-flush"), "small", { flush: true });
  fs.writeFile(at("callback-flush"), "small", { flush: true }, () => {});
  try {
    fs.writeFile(at("invalid-data"), 42 as any, () => {});
  } catch {}
  void fs.promises
    .writeFile(at("aborted-big"), big, { signal: AbortSignal.abort() })
    .catch(() => {});
  process.exit(0);
} else if (role === "throw") {
  fs.writeFileSync(at("uncaught-aborted-append"), "OLD");
  fs.writeFile(at("uncaught-callback-write"), "U", () => {});
  fs.appendFile(at("uncaught-aborted-append"), "X", { signal: AbortSignal.abort() }, () => {});
  throw new Error("uncaught");
} else if (role === "reject") {
  fs.writeFile(at("unhandled-rejection-write"), "R", () => {});
  void Promise.reject(new Error("unhandled"));
} else {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "perry-exit-fs-"));
  for (const r of ["exit", "throw", "reject"]) {
    spawnSync(process.execPath, [...process.execArgv, ...process.argv.slice(1)], {
      env: { ...process.env, [ROLE_ENV]: r, [DIR_ENV]: tmp },
      stdio: "ignore",
    });
  }
  for (const name of fs.readdirSync(tmp).sort()) {
    const text = fs.readFileSync(path.join(tmp, name), "latin1");
    console.log(name, text.length, text.length < 8 ? JSON.stringify(text) : "");
  }
  fs.rmSync(tmp, { recursive: true, force: true });
}
