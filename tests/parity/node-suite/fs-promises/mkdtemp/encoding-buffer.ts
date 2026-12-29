import * as fs from "node:fs";
import * as fsp from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_promises_mkdtemp_encoding_buffer-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));

const dir = await fsp.mkdtemp(ROOT + "/promises-", { encoding: "buffer" });
console.log("promises mkdtemp buffer encoding is buffer:", Buffer.isBuffer(dir));
console.log("promises mkdtemp buffer encoding exists:", fs.existsSync(dir));
