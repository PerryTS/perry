// execFile, execFileSync and promisify(execFile) with each of args, options and
// callback left out: a function ends the list, and an object is the options.
import * as cp from "node:child_process"; import { promisify } from "node:util";
const sh = "/bin/sh"; const cb = (n: string) => (e: any, out: any, err: any) => console.log(n, e ? e.code ?? e.message : null, JSON.stringify(String(out)), Buffer.isBuffer(out));
const attempt = (n: string, f: () => any) => { try { const c = f(); c.stdin?.end?.(); return c; } catch (e: any) { console.log(n, "throws", e.code); } };
const env = { env: { X: "1" }, encoding: "buffer" as const };
const run: Array<[string, () => any]> = [
  ["file,cb", () => cp.execFile("/bin/pwd", cb("file,cb"))],
  ["file,args,cb", () => cp.execFile("/bin/echo", ["a"], cb("file,args,cb"))],
  ["file,opts,cb", () => (cp.execFile as any)("/bin/pwd", { cwd: "/", encoding: "buffer" }, cb("file,opts,cb"))],
  ["file,args,opts,cb", () => cp.execFile(sh, ["-c", "echo $X"], env, cb("file,args,opts,cb"))],
  ["file,null,cb", () => (cp.execFile as any)("/bin/pwd", null, cb("file,null,cb"))],
  ["file,undefined,opts,cb", () => (cp.execFile as any)("/bin/pwd", undefined, { cwd: "/" }, cb("file,undefined,opts,cb"))],
  ["file,null,null,cb", () => (cp.execFile as any)("/bin/pwd", null, null, cb("file,null,null,cb"))],
  ["file,args,null,cb", () => (cp.execFile as any)("/bin/echo", ["b"], null, cb("file,args,null,cb"))],
  ["file,cb,cb2", () => (cp.execFile as any)("/bin/pwd", cb("file,cb,cb2 first"), cb("file,cb,cb2 second"))],
  ["file,string,cb", () => (cp.execFile as any)("/bin/pwd", "x", cb("file,string,cb"))],
  ["file,args,number,cb", () => (cp.execFile as any)("/bin/pwd", [], 1, cb("file,args,number,cb"))],
  ["file,args,opts,number", () => (cp.execFile as any)("/bin/pwd", [], {}, 1)],
  ["exec cmd,cb", () => cp.exec("pwd", cb("exec cmd,cb"))],
  ["exec cmd,opts,cb", () => cp.exec("pwd", { cwd: "/" }, cb("exec cmd,opts,cb"))],
];
process.chdir("/tmp");
for (const [n, f] of run) { attempt(n, f); await new Promise((r) => setTimeout(r, 150)); }
for (const s of [["/bin/pwd"], ["/bin/pwd", { cwd: "/" }], ["/bin/echo", ["c"], { encoding: "utf8" }]] as any[]) { try { console.log("execFileSync", String((cp.execFileSync as any)(...s)).trim()); } catch (e: any) { console.log("execFileSync throws", e.code); } }
for (const s of [["/bin/pwd", { cwd: "/" }], ["/bin/echo", ["d"]]] as any[]) { console.log("spawnSync", String((cp.spawnSync as any)(...s).stdout).trim()); (cp.spawn as any)(...s).stdout.on("data", (d: any) => console.log("spawn", String(d).trim())); await new Promise((r) => setTimeout(r, 150)); }
const p: any = promisify(cp.execFile);
for (const s of [["/bin/pwd"], ["/bin/pwd", { cwd: "/" }], ["/bin/pwd", [], { cwd: "/" }], ["/bin/sh", ["-c", "echo $X"], { env: { X: "2" } }]]) console.log("promisify", (await p(...s)).stdout.trim());
const { execFile } = cp; const alias: any = execFile; alias("/bin/pwd", cb("alias file,cb"));
await new Promise((r) => setTimeout(r, 150));
alias("/bin/pwd", { cwd: "/" }, cb("alias file,opts,cb"));
