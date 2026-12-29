import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_fdatasync-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
const p = ROOT + "/file.txt";
const fd = fs.openSync(p, "w+");
fs.writeSync(fd, "abc");
fs.fdatasyncSync(fd);
fs.fdatasync(fd, (err) => {
  console.log("fdatasync callback err:", err === null);
  fs.closeSync(fd);
  console.log("fdatasync content:", fs.readFileSync(p, "utf8"));
});
