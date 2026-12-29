import * as fsp from "node:fs/promises";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = mkdtempSync(join(tmpdir(), "perry_node_suite_fs_promises_statfs_fields-"));
process.on("exit", () => rmSync(ROOT, { recursive: true, force: true }));

const fields = ["type", "bsize", "blocks", "bfree", "bavail", "files", "ffree"];

const stats = await fsp.statfs(ROOT);
console.log("promises statfs field types:", fields.map((key) => typeof (stats as any)[key]).join(","));
console.log(
  "promises statfs relationships:",
  stats.type >= 0 &&
    stats.bsize > 0 &&
    stats.blocks >= stats.bfree &&
    stats.bfree >= stats.bavail &&
    stats.files >= stats.ffree,
);
