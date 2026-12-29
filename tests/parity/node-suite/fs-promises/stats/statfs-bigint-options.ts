import * as fsp from "node:fs/promises";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = mkdtempSync(join(tmpdir(), "perry_node_suite_fs_promises_statfs_bigint_options-"));
process.on("exit", () => rmSync(ROOT, { recursive: true, force: true }));

const fields = ["type", "bsize", "blocks", "bfree", "bavail", "files", "ffree"];

function show(label: string, st: any) {
  console.log(`${label} types:`, fields.map((key) => typeof st[key]).join(","));
}

const st = await fsp.statfs(ROOT, { bigint: true });
show("promises statfs bigint", st);
