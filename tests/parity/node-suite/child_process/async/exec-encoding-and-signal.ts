// The stdout and stderr of exec() and execFile() have the call's encoding, and
// `signal` ends a running child, with and without a callback.
import { exec, execFile } from "node:child_process";
import { promisify } from "node:util";
const sh = "/bin/sh";
process.on("uncaughtException", (e: any) => console.log("uncaught", e.name, e.message));
const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
const text = (v: any) => (typeof v === "string" ? JSON.stringify(v) : Buffer.isBuffer(v) ? "Buffer " + v.toString("hex") : String(v));
const fault = (e: any) => (e ? [e.name, e.code, e.message.split("\n")[0], "cmd" in e, e.killed, e.signal].join(" | ") : String(e));

type Start = (callback: any) => any;
async function show(name: string, start: Start, during?: (child: any, log: string[]) => void) {
  for (const withCallback of [true, false]) {
    const log: string[] = [];
    const callback = (e: any, out: any, err: any) => log.push(`callback ${fault(e)} ${text(out)} ${text(err)}`);
    const child = start(withCallback ? callback : undefined);
    const chunks: any = { stdout: [], stderr: [] };
    for (const key of ["stdout", "stderr"]) child[key].on("data", (d: any) => chunks[key].push(d));
    child.on("error", (e: any) => log.push(`error ${fault(e)} ${child.killed}`));
    child.on("exit", (code: any, signal: any) => log.push(`exit ${code} ${signal}`));
    const closed = new Promise<void>((resolve) => child.on("close", (code: any, signal: any) => {
      log.push(`close ${code} ${signal}`);
      resolve();
    }));
    during?.(child, log);
    const encoding = child.stdout.readableEncoding;
    await closed;
    await wait(20);
    const join = (list: any[]) => (list.every((d) => typeof d === "string") ? text(list.join("")) : text(Buffer.concat(list)));
    console.log(name, withCallback ? "with a callback" : "without", encoding);
    console.log("  data", join(chunks.stdout), join(chunks.stderr));
    for (const line of log) console.log("  " + line);
  }
}

// a, the euro sign, b
const bytes = "printf 'a\\342\\202\\254b'";
await show("default", (cb) => exec(bytes, cb));
for (const encoding of ["utf8", "UTF-8", "latin1", "binary", "hex", "base64", "ascii", "utf16le", "buffer", null, "no such encoding"] as any[]) {
  await show(`encoding ${encoding}`, (cb) => execFile(sh, ["-c", `${bytes}; ${bytes} >&2`], { encoding }, cb));
}
for (const encoding of ["utf8", "hex", "buffer"]) {
  for (const callback of [undefined, () => {}]) {
    const child: any = execFile("/no/such/program", ["x"], { encoding } as any, callback as any);
    console.log("no program", encoding, child.stdout.readableEncoding, child.stderr.readableEncoding);
    await new Promise<void>((resolve) => child.on("error", (e: any) => {
      console.log("  ", e.code, e.syscall, e.path, e.cmd);
      child.on("close", () => resolve());
    }));
  }
}
await show("character in two chunks", (cb) => execFile(sh, ["-c", "printf 'a\\342\\202'; sleep 0.2; printf '\\254b'"], cb));
await show("half a character", (cb) => execFile(sh, ["-c", "printf 'a\\342\\202'"], cb));
await show("own setEncoding", (cb) => execFile(sh, ["-c", bytes], { encoding: "buffer" }, cb), (child) => child.stdout.setEncoding("hex"));

const euros = "printf '\\342\\202\\254\\342\\202\\254'";
const limit = (name: string, script: string, options: any) =>
  show(`maxBuffer ${name}`, (cb) => execFile(sh, ["-c", `${script}; exec sleep 5`], options, cb));
await limit("bytes of text", euros, { maxBuffer: 5 });
await limit("second chunk", `${euros}; sleep 0.2; ${euros}`, { maxBuffer: 7 });
await limit("stderr", "printf abcdef >&2", { maxBuffer: 4 });
await limit("hex", "printf abcdef", { maxBuffer: 4, encoding: "hex" });
await limit("latin1", bytes, { maxBuffer: 3, encoding: "latin1" });
await limit("buffer", "printf abcdef", { maxBuffer: 4, encoding: "buffer" });
await limit("bytes that are no text", "printf '\\377\\376'", { maxBuffer: 4 });
await show("maxBuffer just reached", (cb) => execFile(sh, ["-c", euros], { maxBuffer: 6 }, cb));

const running = "echo up; exec sleep 5";
for (const options of [{}, { encoding: "buffer" }, { killSignal: "SIGKILL" }] as any[]) {
  let abort: AbortController;
  const signal = () => (abort = new AbortController()).signal;
  const stop = (child: any) => child.stdout.once("data", () => abort.abort());
  await show(`abort execFile ${JSON.stringify(options)}`, (cb) => execFile(sh, ["-c", running], { ...options, signal: signal() }, cb), stop);
  await show(`abort exec ${JSON.stringify(options)}`, (cb) => exec(running, { ...options, signal: signal() }, cb), stop);
}
await show("aborted before", (cb) => execFile(sh, ["-c", "exec sleep 5"], { signal: AbortSignal.abort() }, cb));
{
  let abort: AbortController;
  await show("aborted after the end", (cb) => execFile(sh, ["-c", "echo done"], { signal: (abort = new AbortController()).signal }, cb),
    (child) => child.on("close", () => abort.abort()));
  await show("abort ends the timeout", (cb) =>
    execFile(sh, ["-c", "trap '' TERM; echo up; sleep 1"], { signal: (abort = new AbortController()).signal, timeout: 500, killSignal: "SIGKILL" }, cb),
    (child) => child.stdout.once("data", () => abort.abort()));
}

for (const callback of [undefined, () => {}]) {
  const abort = new AbortController();
  const child = execFile(sh, ["-c", running], { signal: abort.signal }, callback as any);
  child.stdout!.once("data", () => abort.abort());
  await new Promise<void>((resolve) => child.on("close", (code, signal) => {
    console.log("no error listener", typeof callback, code, signal);
    resolve();
  }));
}
{
  const abort = new AbortController();
  const child = execFile(sh, ["-c", running], { signal: abort.signal }, () => { throw new Error("from the callback"); });
  child.on("error", (e) => console.log("the callback threw:", e.message));
  child.stdout!.once("data", () => abort.abort());
  await new Promise<void>((resolve) => child.on("close", () => resolve()));
}
for (const run of [(options: any) => promisify(execFile)(sh, ["-c", running], options), (options: any) => promisify(exec)(running, options)]) {
  const abort = new AbortController();
  const promise: any = run({ signal: abort.signal });
  promise.child.stdout.once("data", () => abort.abort());
  await promise.catch((e: any) => console.log("promisified", fault(e), text(e.stdout), text(e.stderr)));
}
