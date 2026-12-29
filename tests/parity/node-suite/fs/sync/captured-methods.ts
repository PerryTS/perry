import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_captured-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
const write = fs.writeFileSync;
const read = fs.readFileSync;
const exists = fs.existsSync;
write(ROOT + "/file.txt", "captured");
console.log("captured exists:", exists(ROOT + "/file.txt"));
console.log("captured read:", read(ROOT + "/file.txt", "utf8"));
