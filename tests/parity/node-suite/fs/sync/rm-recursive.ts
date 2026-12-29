import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_rm_recursive-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
fs.mkdirSync(ROOT + "/child");
fs.writeFileSync(ROOT + "/child/file.txt", "x");
console.log("nested exists before:", fs.existsSync(ROOT + "/child/file.txt"));
fs.rmSync(ROOT, { recursive: true, force: true });
console.log("root gone after:", !fs.existsSync(ROOT));
