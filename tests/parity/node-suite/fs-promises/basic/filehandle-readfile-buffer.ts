import * as fsp from "node:fs/promises";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = mkdtempSync(join(tmpdir(), "perry_node_suite_fs_promises_filehandle_readfile_buffer-"));
process.on("exit", () => rmSync(ROOT, { recursive: true, force: true }));
const p = ROOT + "/file.txt";
await fsp.writeFile(p, "buffer-data");

const fh = await fsp.open(p, "r");
const data = await fh.readFile();
console.log("fh readFile buffer text:", data.toString("utf8"));
await fh.close();
