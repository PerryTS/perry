import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_cb_read-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
fs.writeFileSync(ROOT + "/file.txt", "callback");
await new Promise<void>((resolve) => {
  fs.readFile(ROOT + "/file.txt", "utf8", (err, data) => {
    console.log("callback err null:", err === null);
    console.log("callback data:", data);
    resolve();
  });
});
