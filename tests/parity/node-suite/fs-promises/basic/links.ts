import * as fsp from "node:fs/promises";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = mkdtempSync(join(tmpdir(), "perry_node_suite_fs_promises_links-"));
process.on("exit", () => rmSync(ROOT, { recursive: true, force: true }));
const target = ROOT + "/target.txt";
const hard = ROOT + "/hard.txt";
const sym = ROOT + "/sym.txt";
await fsp.writeFile(target, "linked");
await fsp.link(target, hard);
console.log("promises hardlink content:", await fsp.readFile(hard, "utf8"));
console.log("promises hardlink nlink:", (await fsp.stat(target)).nlink >= 2);
await fsp.symlink(target, sym);
const linkTarget = await fsp.readlink(sym);
console.log("promises readlink target suffix:", linkTarget.endsWith("target.txt"));
console.log("promises lstat symlink:", (await fsp.lstat(sym)).isSymbolicLink());
console.log("promises stat follows link:", (await fsp.stat(sym)).isFile());
