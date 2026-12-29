import * as fsp from "node:fs/promises";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = mkdtempSync(join(tmpdir(), "perry_node_suite_fsp_readfile_options-"));
process.on("exit", () => rmSync(ROOT, { recursive: true, force: true }));
const p = ROOT + "/file.txt";
await fsp.writeFile(p, "promise options");

const text = await fsp.readFile(p, { encoding: "utf8", flag: "r" });
console.log("object encoding:", text);

const buf = await fsp.readFile(p, { encoding: null, flag: "r" });
console.log("object null isBuffer:", Buffer.isBuffer(buf));
console.log("object null text:", buf.toString("utf8"));

const flagOnly = await fsp.readFile(p, { flag: "r" });
console.log("flag only isBuffer:", Buffer.isBuffer(flagOnly));
console.log("flag only text:", flagOnly.toString("utf8"));
