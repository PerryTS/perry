// `process.exit` ends a program whose watchers are open, with its output and code.
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perry-exit-with-open-watch-"));
fs.watch(dir, () => {});
fs.watch(dir, { recursive: true }, () => {});
process.on("exit", (code) => {
  fs.rmSync(dir, { recursive: true, force: true });
  console.log("exit", code);
});
process.exit(7);
