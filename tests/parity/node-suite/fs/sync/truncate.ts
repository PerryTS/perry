import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_truncate-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
const p = ROOT + "/file.txt";
fs.writeFileSync(p, "1234567890");
fs.truncateSync(p, 4);
console.log("truncate shorter:", fs.readFileSync(p, "utf8"));
fs.truncateSync(p, 6);
console.log("truncate extended size:", fs.statSync(p).size);
