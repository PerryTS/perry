import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_mkdir_recursive-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
fs.mkdirSync(ROOT + "/a/b/c", { recursive: true });
fs.writeFileSync(ROOT + "/a/b/c/file.txt", "nested");
console.log("nested dir exists:", fs.statSync(ROOT + "/a/b/c").isDirectory());
console.log("nested content:", fs.readFileSync(ROOT + "/a/b/c/file.txt", "utf8"));
