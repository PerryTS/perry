// `end` and `destroy` of process.stdout and process.stderr, on a pipe and on a file.
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
const arg = process.argv[2];
const fd = process.env.W === "err" ? process.stderr : process.stdout;
const note = (s: string) => fs.appendFileSync(process.env.N!, s + "\n");
const show = (a: any[]) => a.length + ":" + a.map((x) => (x instanceof Error ? (x as any).code ?? x.message : String(x))).join(",");
const S: any = fd;
if (arg) {
  S.on("error", () => {});
  process.on("exit", (c) => note("exit " + c));
  if (arg === "1") note("ret " + (S.end("text\n") === S));
  if (arg === "2") S.end("dGV4dAo=", "base64", (...a: any[]) => note("cb " + show(a)));
  if (arg === "3") S.end("cbonly\n", (...a: any[]) => note("cb " + show(a)));
  if (arg === "4") S.end((...a: any[]) => note("cb " + show(a)));
  if (arg === "5") { S.write("a\n"); S.end(Buffer.from("buf\n")); S.write("late", (...a: any[]) => note("late " + show(a))); }
  if (arg === "6") { S.end(); note(String(S.writable)); setTimeout(() => note(String(S.writable)), 20); }
  if (arg === "7") { S.write("w\n", (...a: any[]) => note("w " + show(a))); S.end("e\n"); }
  if (arg === "8") { S.end("x".repeat(300000) + "\n", (...a: any[]) => note("cb " + show(a))); }
  if (arg === "9") { S.destroy(); S.write("gone\n", (...a: any[]) => note("w " + show(a))); }
  if (arg === "10") { S.end("a\n"); S.end("b\n", (...a: any[]) => note("cb " + show(a))); }
  if (arg === "11") { S.destroy(new Error("x"), (...a: any[]) => note("cb " + show(a))); }
} else {
  const self = /node(\.exe)?$/.test(process.execPath) ? [process.execPath, "--experimental-strip-types", "--no-warnings", process.argv[1]] : [process.execPath];
  for (const W of ["out", "err"]) for (const kind of ["pipe", "file"]) for (let i = 1; i <= 11; i++) {
    const N = os.tmpdir() + "/stdio-end-note." + process.pid; fs.writeFileSync(N, "");
    const F = os.tmpdir() + "/stdio-end-out." + process.pid; const f = fs.openSync(F, "w");
    const r = spawnSync(self[0], [...self.slice(1), String(i)], { env: { ...process.env, W, N }, stdio: ["ignore", kind === "file" && W === "out" ? f : "pipe", kind === "file" && W === "err" ? f : "pipe"] });
    fs.closeSync(f); const t = (kind === "file" ? fs.readFileSync(F) : W === "out" ? r.stdout : r.stderr).toString();
    const o = (W === "out" ? r.stderr : r.stdout)?.toString() ?? "";
    console.log(W, kind, i, "status", r.status, "len", t.length, JSON.stringify(t.slice(0, 40)), "other", JSON.stringify(o.slice(0, 200)), "|", fs.readFileSync(N, "utf8").trim().split("\n").join(" > "));
  }
}
