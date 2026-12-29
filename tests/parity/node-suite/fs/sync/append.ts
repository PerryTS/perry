import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_append-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
const p = ROOT + "/append.txt";
fs.writeFileSync(p, "A");
fs.appendFileSync(p, "B");
fs.appendFileSync(p, "C");
console.log("append content:", fs.readFileSync(p, "utf8"));
