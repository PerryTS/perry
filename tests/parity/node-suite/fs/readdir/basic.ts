import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_readdir-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
fs.writeFileSync(ROOT + "/b.txt", "b");
fs.writeFileSync(ROOT + "/a.txt", "a");
const names = fs.readdirSync(ROOT).slice().sort();
console.log("readdir length:", names.length);
console.log("readdir first:", names[0]);
console.log("readdir second:", names[1]);
