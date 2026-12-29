import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_callback_write_append_flush_options-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));

const path = ROOT + "/callback.txt";
fs.writeFile(path, "write", { flush: true }, (err) => {
  console.log("write callback flush err:", err === null);
  fs.appendFile(path, "-append", { flush: true }, (err2) => {
    console.log("append callback flush err:", err2 === null);
    console.log("write append callback flush content:", fs.readFileSync(path, "utf8"));
  });
});
