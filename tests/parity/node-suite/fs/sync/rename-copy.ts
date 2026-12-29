import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_rename-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
const a = ROOT + "/a.txt";
const b = ROOT + "/b.txt";
const c = ROOT + "/c.txt";
fs.writeFileSync(a, "move me");
fs.renameSync(a, b);
console.log("rename source gone:", !fs.existsSync(a));
console.log("rename dest content:", fs.readFileSync(b, "utf8"));
fs.copyFileSync(b, c);
console.log("copy content:", fs.readFileSync(c, "utf8"));
