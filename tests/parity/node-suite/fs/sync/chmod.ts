import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_chmod-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
const p = ROOT + "/file.txt";
fs.writeFileSync(p, "x");
fs.chmodSync(p, 0o644);
const st = fs.statSync(p);
console.log("mode number:", typeof st.mode === "number");
console.log("mode suffix:", (st.mode & 0o777).toString(8));
