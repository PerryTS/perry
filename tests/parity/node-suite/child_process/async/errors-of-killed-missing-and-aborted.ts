// The fields of the errors of exec, execFile and spawn: a child ended by a
// signal, a program that is not there, and an aborted `signal`.
import { exec, execFile, spawn } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";

const fields = (e: any) => {
  if (!e) return String(e);
  const own = Object.keys(e).filter((k) => k !== "stdout" && k !== "stderr" && k !== "name");
  return `${e.name} "${e.message.split("\n")[0]}" ` + own.map((k) => `${k}=${k === "errno" ? typeof e[k] : JSON.stringify(e[k])}`).join(" ") +
    ("cause" in e ? ` cause=${e.cause?.name ?? e.cause}` : "");
};
const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
async function run(name: string, start: (callback?: any) => any, during?: (child: any) => void, bare = true) {
  for (const withCallback of bare ? [true, false] : [true]) {
    const log: string[] = [];
    const child = start(withCallback ? (e: any) => log.push("callback " + fields(e)) : undefined);
    child.on("error", (e: any) => log.push("error " + fields(e)));
    const closed = new Promise<void>((resolve) => child.on("close", (_: any, signal: any) => {
      log.push(`close ${signal} killed=${child.killed}`);
      resolve();
    }));
    during?.(child);
    await closed;
    await wait(20);
    console.log(name, withCallback ? "with a callback" : "without");
    for (const line of log) console.log("  " + line);
  }
}
const rejects = (name: string, promise: Promise<any>) =>
  promise.then((r) => console.log(name, "resolved", r), (e) => console.log(name, fields(e), JSON.stringify([e.stdout, e.stderr])));

// Ended by a signal: `code` is null, and `killed` tells who sent it.
const suicide = "kill -9 $$";
await run("exec kills itself", (cb) => exec(suicide, cb));
await run("execFile kills itself", (cb) => execFile("/bin/sh", ["-c", "kill -TERM $$"], cb));
await rejects("promisified exec kills itself", promisify(exec)(suicide));
await rejects("promisified execFile kills itself", promisify(execFile)("/bin/sh", ["-c", suicide]));
await run("child.kill()", (cb) => execFile("/bin/sh", ["-c", "echo up; exec sleep 5"], cb), (child) => child.stdout.once("data", () => child.kill()));
await run("child.kill(), then an exit code", (cb) => execFile("/bin/sh", ["-c", "trap 'exit 3' TERM; echo up; while :; do sleep 0.05; done"], cb),
  (child) => child.stdout.once("data", () => child.kill()));
await run("timeout", (cb) => execFile("/bin/sh", ["-c", "exec sleep 5"], { timeout: 50 }, cb), undefined, false);
// The child decides how it ends when the timeout's signal comes.
const loop = "while :; do sleep 0.02; done";
for (const end of ["exit 0", "exit 3", "kill -9 $$"]) {
  await run(`timeout, then ${end}`, (cb) => execFile("/bin/sh", ["-c", `trap '${end}' TERM; ${loop}`], { timeout: 200 }, cb), undefined, false);
}
await run("timeout with a killSignal", (cb) => exec("exec sleep 5", { timeout: 50, killSignal: "SIGKILL" }, cb), undefined, false);
// The child has gone and its own child holds the pipes open.
for (const code of [0, 3]) {
  const start = Date.now();
  await run(`timeout after exit ${code}`, (cb) => exec(`sleep 3 & exit ${code}`, { timeout: 200 }, cb), undefined, false);
  console.log("  soon", Date.now() - start < 2000);
}
// Output that came before the timeout, and after the exit.
await new Promise<void>((resolve) => exec("printf early; sleep 2 & printf late; exit 0", { timeout: 300 }, (e, stdout, stderr) => {
  console.log("output before the timeout", e, JSON.stringify([stdout, stderr]));
  resolve();
}));
await run("maxBuffer", (cb) => execFile("/bin/sh", ["-c", "printf abcdef; exec sleep 5"], { maxBuffer: 3 }, cb), undefined, false);
await run("exit code", (cb) => exec("exit 3", cb));
await run("child.kill() after the exit", (cb) => exec("exit 3", cb), (child) => child.on("exit", () => console.log("kill", child.kill(), child.killed)));

// Not started.
await run("execFile of no program", (cb) => execFile("./no such program", ["a", "b c"], cb));
await run("execFile without arguments", (cb) => execFile("./no such program", cb));
await run("exec in no directory", (cb) => exec("echo a", { cwd: "./no such directory" }, cb));
await run("execFile of a bare name in no directory", (cb) => execFile("sleep", ["1"], { cwd: "./no such directory" }, cb), (child) => console.log("spawnfile", child.spawnfile));
const directory = mkdtempSync(join(tmpdir(), "perry-errors-"));
writeFileSync(join(directory, "plain file"), "no program\n", { mode: 0o644 });
const before = process.cwd();
process.chdir(directory);
await run("execFile of a plain file", (cb) => execFile("./plain file", ["a"], cb));
await run("spawn of a plain file", () => spawn("./plain file", ["a"]), undefined, false);
await rejects("promisified execFile of a plain file", promisify(execFile)("./plain file", ["a"]));
process.chdir(before);
rmSync(directory, { recursive: true });
await run("spawn of no program", () => spawn("./no such program", ["a"]), undefined, false);
await run("child.kill() of no program", () => spawn("./no such program"), (child) => console.log("kill", child.kill(), child.killed), false);
await rejects("promisified execFile of no program", promisify(execFile)("./no such program", ["a"]));

// Aborted: the error's `cause` is the reason of the signal.
const sleep = "exec sleep 5";
const started: [string, (options: any, cb?: any) => any][] = [
  ["exec", (options, cb) => exec(sleep, options, cb)],
  ["execFile", (options, cb) => execFile("/bin/sh", ["-c", sleep], options, cb)],
  ["spawn", (options) => spawn("/bin/sh", ["-c", sleep], options)],
];
for (const [name, start] of started) {
  const bare = name !== "spawn";
  let abort = new AbortController();
  await run(`${name} aborted`, (cb) => start({ signal: (abort = new AbortController()).signal }, cb), () => setTimeout(() => abort.abort(), 30), bare);
  await run(`${name} aborted with a reason`, (cb) => start({ signal: (abort = new AbortController()).signal }, cb), () => setTimeout(() => abort.abort(new RangeError("why")), 30), bare);
  await run(`${name} with an aborted signal`, (cb) => start({ signal: AbortSignal.abort("early") }, cb), undefined, bare);
}
for (const options of [{ signal: AbortSignal.abort() }, { signal: AbortSignal.abort(null) }]) {
  await rejects("promisified exec with an aborted signal", promisify(exec)(sleep, options));
  await rejects("promisified execFile with an aborted signal", promisify(execFile)("/bin/sh", ["-c", sleep], options));
}
const ended: [string, (options: any, cb?: any) => any][] = [
  ["exec", (options, cb) => exec("exit 0", options, cb)],
  ["execFile", (options, cb) => execFile("/bin/sh", ["-c", "exit 0"], options, cb)],
  ["spawn", (options) => spawn("/bin/sh", ["-c", "exit 0"], options)],
];
for (const [name, start] of ended) {
  let abort: AbortController;
  await run(`${name} aborted after the exit`, (cb) => start({ signal: (abort = new AbortController()).signal }, cb), (child) => child.on("exit", () => abort.abort()), name !== "spawn");
}
