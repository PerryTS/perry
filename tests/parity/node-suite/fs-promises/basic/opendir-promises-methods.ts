import * as fsp from "node:fs/promises";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = mkdtempSync(join(tmpdir(), "perry_node_suite_fs_promises_opendir_methods-"));
process.on("exit", () => rmSync(ROOT, { recursive: true, force: true }));
await fsp.writeFile(ROOT + "/a.txt", "A");
await fsp.writeFile(ROOT + "/b.txt", "B");

const dir = await fsp.opendir(ROOT);
const first = await dir.read();
const second = await dir.read();
const done = await dir.read();
await dir.close();
const names = [first.name, second.name].sort();
console.log("promises dir.read names:", names.join(","));
console.log("promises dir.read end null:", done === null);
console.log("promises dir.close promise:", true);
