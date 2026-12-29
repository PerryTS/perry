import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_rw-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
const p = ROOT + "/file.txt";
console.log("exists before:", fs.existsSync(p));
fs.writeFileSync(p, "hello");
console.log("exists after:", fs.existsSync(p));
console.log("read utf8:", fs.readFileSync(p, "utf8"));
