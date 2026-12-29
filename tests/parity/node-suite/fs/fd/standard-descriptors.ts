// fs calls on the descriptors 0, 1 and 2, here pipes of a child process.
import { spawnSync } from "node:child_process";
import * as fs from "node:fs";

if (process.argv.includes("child")) {
  const input = fs.readFileSync(0, "utf8");
  fs.writeSync(1, "out " + input);
  fs.writeSync(2, "err " + input);
  fs.writeFileSync(1, "file\n");
  console.log(typeof fs.fstatSync(1).mode);
} else {
  const self = /node(\.exe)?$/.test(process.execPath) ? [...process.execArgv, process.argv[1]] : [];
  const child = spawnSync(process.execPath, [...self, "child"], { input: "text\n", encoding: "utf8" });
  console.log(child.status, JSON.stringify(child.stdout), JSON.stringify(child.stderr));
}
