import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_cb_write-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
const p = ROOT + "/file.txt";
await new Promise<void>((resolve) => {
  fs.writeFile(p, "A", (err) => {
    console.log("write err null:", err === null);
    resolve();
  });
});
await new Promise<void>((resolve) => {
  fs.appendFile(p, "B", (err) => {
    console.log("append err null:", err === null);
    resolve();
  });
});
console.log("callback write content:", fs.readFileSync(p, "utf8"));
