import * as fsp from "node:fs/promises";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = mkdtempSync(join(tmpdir(), "perry_node_suite_fsp_readdir_buffer_encoding-"));
process.on("exit", () => rmSync(ROOT, { recursive: true, force: true }));
await fsp.writeFile(ROOT + "/a.txt", "a");
await fsp.writeFile(ROOT + "/b.txt", "b");

const entries = await fsp.readdir(Buffer.from(ROOT), { encoding: "buffer" });
console.log("promises entry isBuffer:", Buffer.isBuffer(entries[0]));
console.log("promises entries:", entries.map((x) => x.toString("utf8")).join(","));
