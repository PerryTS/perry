// The `shell` option of execFile and execFileSync, and the `killSignal` check of
// exec, execFile and their sync forms.
import { exec, execFile, execFileSync, execSync } from "node:child_process";
import { promisify } from "node:util";

const attempt = (f: () => unknown) => {
  try {
    return String(f());
  } catch (e: any) {
    return `${e.name} ${e.code} ${e.message}`;
  }
};
const run = (name: string, start: (callback: any) => any) =>
  new Promise<void>((resolve) => {
    let child: any;
    try {
      child = start((e: any, out: any, err: any) =>
        console.log(name, e && [e.message, e.code, e.syscall, e.path, e.spawnargs, e.cmd], JSON.stringify([out, err]), child.spawnfile));
    } catch (e: any) {
      console.log(name, "threw", e.name, e.code, e.message);
      return resolve();
    }
    child.on("error", () => {});
    child.on("close", () => resolve());
  });

const args = ["a  b", "$WORD;", "echo", "c"];
for (const shell of [true, "/bin/sh", "sh", false, undefined, null, ""] as any[]) {
  const options = { shell, env: { WORD: "w", PATH: process.env.PATH } };
  await run(`shell ${JSON.stringify(shell)}`, (cb) => execFile("echo", args, options, cb));
  console.log(attempt(() => execFileSync("echo", args, options)));
  await promisify(execFile)("echo", args, options).then((r) => console.log("promisified", JSON.stringify(r)));
}
await run("a line alone", (cb) => execFile("echo a | cat; exit 3", { shell: true }, cb));
console.log(attempt(() => execFileSync("echo a | cat", { shell: true })), attempt(() => execFileSync("exit", ["3"], { shell: true })));
await run("no such shell", (cb) => execFile("echo", ["a"], { shell: "./no such shell" }, cb));
await run("exec with a bare shell in no directory", (cb) => exec("echo a", { shell: "sh", cwd: "./no such directory" }, cb));
await run("shell of a wrong type", (cb) => execFile("echo", ["a"], { shell: 1 as any }, cb));
console.log(attempt(() => execFileSync("echo", ["a"], { shell: {} as any })));

for (const killSignal of ["SIGFOO", "", 0, 1000, true, {}, "sigkill", "SIGXCPU", 9, null, undefined] as any[]) {
  console.log("killSignal", typeof killSignal, killSignal);
  await run("exec", (cb) => exec("echo a", { killSignal }, cb));
  await run("execFile", (cb) => execFile("echo", ["a"], { killSignal }, cb));
  console.log("sync", attempt(() => execSync("echo a", { killSignal })), attempt(() => execFileSync("echo", ["a"], { killSignal })));
  for (const start of [() => promisify(exec)("echo a", { killSignal }), () => promisify(execFile)("echo", ["a"], { killSignal })]) {
    try {
      const promise = start();
      console.log("promisified", JSON.stringify(await promise));
    } catch (e: any) {
      console.log("promisified", e.code);
    }
  }
}
