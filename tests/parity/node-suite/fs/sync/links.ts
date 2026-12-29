import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_links-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
const target = ROOT + "/target.txt";
const hard = ROOT + "/hard.txt";
const sym = ROOT + "/sym.txt";
fs.writeFileSync(target, "linked");
fs.linkSync(target, hard);
console.log("hardlink content:", fs.readFileSync(hard, "utf8"));
fs.symlinkSync(target, sym);
console.log("readlink target:", fs.readlinkSync(sym).replace(ROOT, "<root>"));
console.log("lstat isSymbolicLink:", fs.lstatSync(sym).isSymbolicLink());
console.log("stat follows link:", fs.statSync(sym).isFile());
