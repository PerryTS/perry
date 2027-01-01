// A child that never started has no outputs: `output` is null, `pid` is 0.
import { execFileSync, spawnSync } from "node:child_process";

const missing = "no-such-program-here";
const fields = (value: any) => ["code", "syscall", "path", "status", "signal", "output", "pid", "stdout", "stderr"].map((name) => name + "=" + String(value[name])).join(" ");
for (const options of [undefined, { encoding: "utf8" }, { stdio: "inherit" }, { stdio: ["pipe", "pipe", "pipe", "pipe"] }] as any[]) {
  try {
    execFileSync(missing, ["a"], options);
  } catch (e: any) {
    console.log(fields(e));
  }
}
const result: any = spawnSync(missing, ["a"]);
console.log(result.error.code, result.status, result.output, result.pid, result.stdout);
