import * as fs from "node:fs";
import * as fsp from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_promises_truncate_default_length-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));

const path = ROOT + "/file.txt";
await fsp.writeFile(path, "abcdef");
await fsp.truncate(Buffer.from(path));
console.log("promises truncate default size:", fs.statSync(path).size);
