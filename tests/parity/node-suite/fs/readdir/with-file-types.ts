import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_dirent-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
fs.mkdirSync(ROOT + "/dir");
fs.writeFileSync(ROOT + "/file.txt", "f");
const entries = fs.readdirSync(ROOT, { withFileTypes: true }).slice().sort((a, b) => a.name.localeCompare(b.name));
console.log("dirent length:", entries.length);
console.log("first name:", entries[0].name);
console.log("first isDirectory:", entries[0].isDirectory());
console.log("second name:", entries[1].name);
console.log("second isFile:", entries[1].isFile());
