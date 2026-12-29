import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_stat_dir-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
const st = fs.statSync(ROOT);
console.log("dir isFile:", st.isFile());
console.log("dir isDirectory:", st.isDirectory());
console.log("mode number:", typeof st.mode === "number");
