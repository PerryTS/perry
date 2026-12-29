import * as fsp from "node:fs/promises";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = mkdtempSync(join(tmpdir(), "perry_node_suite_fsp_mkdtemp_buffer_prefix-"));
process.on("exit", () => rmSync(ROOT, { recursive: true, force: true }));

const made = await fsp.mkdtemp(Buffer.from(ROOT + "/tmp-"));
console.log("promises prefix:", made.indexOf(ROOT + "/tmp-") === 0);
console.log("promises exists:", (await fsp.stat(made)).isDirectory());
