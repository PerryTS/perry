import * as fsp from "node:fs/promises";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = mkdtempSync(join(tmpdir(), "perry_node_suite_fs_promises_filehandle_readfile_options-"));
process.on("exit", () => rmSync(ROOT, { recursive: true, force: true }));
const p = ROOT + "/file.txt";
await fsp.writeFile(p, "handle options");

const fh = await fsp.open(p, "r");
const text = await fh.readFile({ encoding: "utf8" });
console.log("fh object encoding:", text);

const buf = await fh.readFile({ encoding: null });
console.log("fh object null isBuffer:", Buffer.isBuffer(buf));
console.log("fh object null text:", buf.toString("utf8"));
await fh.close();
