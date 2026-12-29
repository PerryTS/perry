import * as fsp from "node:fs/promises";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = mkdtempSync(join(tmpdir(), "perry_node_suite_fs_promises_filehandle_chmod-"));
process.on("exit", () => rmSync(ROOT, { recursive: true, force: true }));
const p = ROOT + "/file.txt";
await fsp.writeFile(p, "mode");
const handle = await fsp.open(p, "r+");
await handle.chmod(0o600);
let stats = await handle.stat();
console.log("filehandle chmod mode:", (stats.mode & 0o777).toString(8));
await handle.close();
