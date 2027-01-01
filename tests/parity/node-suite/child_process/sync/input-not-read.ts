// A child that exits without reading all of `input`: the result has the error of
// the pipe beside what the child printed and its exit status.
import { execFileSync, spawnSync } from "node:child_process";

const code = process.platform === "win32" ? "EOF" : "EPIPE";
const shell = process.platform === "win32" ? "cmd" : "sh";
const args = (script: string) => [process.platform === "win32" ? "/c" : "-c", script];
const input = Buffer.alloc(4 << 20, 97);
const result: any = spawnSync(shell, args("echo out&& exit 3"), { input, encoding: "utf8" });
console.log(result.error?.code === code, result.error?.syscall === "spawnSync " + shell, result.status, result.stdout.trim());
try {
  execFileSync(shell, args("exit 0"), { input });
  console.log("no error");
} catch (e: any) {
  console.log(e.code === code, e.status);
}
const small = spawnSync(process.platform === "win32" ? "findstr" : "cat", process.platform === "win32" ? ["a"] : [], { input: "a\n", encoding: "utf8" });
console.log(small.error, small.status, small.stdout.trim());
