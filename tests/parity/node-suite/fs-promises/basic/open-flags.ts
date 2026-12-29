import * as fsp from "node:fs/promises";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = mkdtempSync(join(tmpdir(), "perry_node_suite_fs_promises_open_flags-"));
process.on("exit", () => rmSync(ROOT, { recursive: true, force: true }));
const p = ROOT + "/file.txt";

let fh = await fsp.open(p, "wx");
console.log("promises open wx fd:", fh.fd >= 0);
await fh.write("one");
await fh.close();
console.log("promises open wx content:", await fsp.readFile(p, "utf8"));

fh = await fsp.open(p, "a+");
await fh.write(" two");
await fh.close();
console.log("promises open a+ content:", await fsp.readFile(p, "utf8"));
