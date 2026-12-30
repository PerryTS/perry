import * as fsp from "node:fs/promises";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = mkdtempSync(join(tmpdir(), "perry_node_suite_fs_promises_opendir-"));
process.on("exit", () => rmSync(ROOT, { recursive: true, force: true }));
await fsp.writeFile(ROOT + "/a.txt", "A");
await fsp.writeFile(ROOT + "/b.txt", "B");

const dir = await fsp.opendir(ROOT);
console.log("promises dir path:", dir.path === ROOT);
const a = dir.readSync();
const b = dir.readSync();
const end = dir.readSync();
const names = [a.name, b.name].sort();
console.log("promises opendir names:", names.join(","));
console.log("promises opendir end:", end === null);
await new Promise((resolve) => dir.close(resolve));
