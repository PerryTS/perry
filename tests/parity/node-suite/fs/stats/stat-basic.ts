import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_stat-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
const p = ROOT + "/file.txt";
fs.writeFileSync(p, "12345");
const st = fs.statSync(p);
console.log("stat object:", st !== null && typeof st === "object");
console.log("stat isFile:", st.isFile());
console.log("stat isDirectory:", st.isDirectory());
console.log("stat size:", st.size);

console.log("stat uid number:", typeof st.uid === "number");
console.log("stat gid number:", typeof st.gid === "number");
