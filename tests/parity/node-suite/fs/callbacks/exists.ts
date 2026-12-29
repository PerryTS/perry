(process as any).emitWarning = () => {};
import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_exists_callback-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
const p = ROOT + "/file.txt";
fs.writeFileSync(p, "exists");

await new Promise<void>((resolve) => {
  fs.exists(p, (exists) => {
    console.log("exists callback true:", exists);
    resolve();
  });
});
await new Promise<void>((resolve) => {
  fs.exists(ROOT + "/missing.txt", (exists) => {
    console.log("exists callback false:", exists);
    resolve();
  });
});
