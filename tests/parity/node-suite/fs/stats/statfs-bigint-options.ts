import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_statfs_bigint_options-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));

const fields = ["type", "bsize", "blocks", "bfree", "bavail", "files", "ffree"];

function show(label: string, st: any) {
  console.log(`${label} types:`, fields.map((key) => typeof st[key]).join(","));
}

const st = fs.statfsSync(ROOT, { bigint: true });
show("statfsSync bigint", st);

fs.statfs(ROOT, { bigint: true }, (err, cst) => {
  console.log("statfs callback bigint err:", err === null);
  show("statfs callback bigint", cst);
});
