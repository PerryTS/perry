import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_readv_writev-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
const p = ROOT + "/file.txt";
const fd = fs.openSync(p, "w+");
const written = fs.writevSync(fd, [Buffer.from("ab"), Buffer.from("cd"), Buffer.from("ef")]);
console.log("writev bytes:", written);
fs.fsyncSync(fd);
const b1 = Buffer.alloc(2);
const b2 = Buffer.alloc(3);
const read = fs.readvSync(fd, [b1, b2], 1);
fs.closeSync(fd);
console.log("readv bytes:", read);
console.log("readv text:", b1.toString("utf8") + ":" + b2.toString("utf8"));
console.log("writev content:", fs.readFileSync(p, "utf8"));
