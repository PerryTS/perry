// process.exit as a value: a given undefined clears process.exitCode, no argument keeps it.
import { spawnSync } from "node:child_process";

if (process.argv.includes("child")) {
  process.exitCode = 3;
  const exit: any = process.exit;
  if (process.argv.includes("undefined")) exit(undefined);
  exit();
} else {
  const self = /node(\.exe)?$/.test(process.execPath) ? [...process.execArgv, process.argv[1]] : [];
  for (const kind of ["undefined", "none"]) {
    console.log(kind, spawnSync(process.execPath, [...self, "child", kind]).status);
  }
}
