// exec() and execFile() return a ChildProcess at once, with or without a callback.
import { exec, execFile } from "node:child_process";
import cp from "node:child_process";
process.on("uncaughtException", (e: any) => console.log("uncaught", e.message, e.code));
const show = (name: string, child: any) => new Promise<void>((done) => {
  console.log(name, typeof child, typeof child?.pid, child?.exitCode, child?.stdin?.writable, child?.stdout?.readable);
  if (typeof child !== "object") return done();
  let out = "", err = "";
  child.stdout?.on("data", (d: any) => { out += typeof d + ":" + d; });
  child.stderr?.on("data", (d: any) => { err += typeof d + ":" + d; });
  child.on("exit", (code: any, signal: any) => console.log("  exit", code, signal));
  child.on("error", (e: any) => { console.log("  error", e.code, e.syscall); setTimeout(done, 20); });
  child.on("close", (code: any, signal: any) => { console.log("  close", code, signal, JSON.stringify(out), JSON.stringify(err)); setTimeout(done, 5); });
});
const sh = "/bin/sh";
await show("exec", exec("echo out; echo err >&2"));
await show("exec options", exec("echo $X", { env: { X: "value" } }));
await show("exec exit 3", exec("exit 3"));
await show("execFile", execFile("/bin/echo"));
await show("execFile args", execFile("/bin/echo", ["a", "b"]));
await show("execFile options", execFile("/bin/echo", { encoding: "utf8" }));
await show("execFile args options", execFile(sh, ["-c", "echo $X"], { env: { X: "value" } }));
await show("execFile undefined", execFile("/bin/echo", ["u"], undefined, undefined));
await show("execFile null", execFile("/bin/echo", ["n"], null, null));
await show("execFile fails", execFile(sh, ["-c", "echo part; exit 4"]));
await show("namespace", cp.execFile("/bin/echo", ["ns"]));
await show("buffer", execFile("/bin/echo", ["b"], { encoding: "buffer" }));
{ const child: any = execFile("/bin/cat"); const p = show("stdin", child); child.stdin?.write("typed\n"); child.stdin?.end(); await p; }
{ const child: any = execFile("/bin/sleep", ["5"]); const p = show("kill", child); console.log("  kill", child.kill?.()); await p; }
{ const child: any = execFile("/bin/sleep", ["5"], { timeout: 50 }); await show("timeout", child); }
{ const a = new AbortController(); const child: any = execFile("/bin/sleep", ["5"], { signal: a.signal }); const p = show("signal", child); a.abort(); await p; }
await show("missing program", execFile("/no/such/program", ["x"]));
await new Promise<void>((done) => {
  const child: any = execFile("/no/such/program", (e: any) => { console.log("missing, callback", e.code, child.exitCode); done(); });
  console.log("missing, at once", child.exitCode);
});
{ const t = Date.now(); const child: any = execFile("/bin/sleep", ["0.3"]); console.log("returns at once", Date.now() - t < 200); await show("sleep", child); }
