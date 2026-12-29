import * as fsp from "node:fs/promises";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = mkdtempSync(join(tmpdir(), "perry_node_suite_fs_promises_opendir_options-"));
process.on("exit", () => rmSync(ROOT, { recursive: true, force: true }));
await fsp.writeFile(ROOT + "/b.txt", "b");
await fsp.writeFile(ROOT + "/a.txt", "a");

const dir = await fsp.opendir(ROOT, { bufferSize: 1 });
console.log("promises opendir options path:", dir.path === ROOT);
const first = dir.readSync();
const second = await dir.read();
console.log("promises opendir options dirents:", [first.name + ":" + first.isFile(), second.name + ":" + second.isFile()].sort().join(","));
await dir.close();
console.log("promises opendir options closed:", true);
