import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_truncate_default_length-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));

const syncPath = ROOT + "/sync.txt";
fs.writeFileSync(syncPath, "abcdef");
fs.truncateSync(Buffer.from(syncPath));
console.log("truncateSync default size:", fs.statSync(syncPath).size);

const callbackPath = ROOT + "/callback.txt";
fs.writeFileSync(callbackPath, "abcdef");
fs.truncate(Buffer.from(callbackPath), (err) => {
  console.log("truncate callback default err:", err === null);
  console.log("truncate callback default size:", fs.statSync(callbackPath).size);
});
