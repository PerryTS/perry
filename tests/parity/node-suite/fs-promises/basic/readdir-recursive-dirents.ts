import * as fsp from "node:fs/promises";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = mkdtempSync(join(tmpdir(), "perry_node_suite_fs_promises_readdir_recursive_dirents-"));
process.on("exit", () => rmSync(ROOT, { recursive: true, force: true }));
await fsp.mkdir(ROOT + "/a", { recursive: true });
await fsp.writeFile(ROOT + "/root.txt", "root");
await fsp.writeFile(ROOT + "/a/child.txt", "child");

const entries = await fsp.readdir(ROOT, { recursive: true, withFileTypes: true });
for (const ent of entries) {
  const parent = (ent as any).parentPath || (ent as any).path;
  const parentName = parent === ROOT ? "." : parent.slice(ROOT.length + 1);
  console.log("promises recursive dirent:", ent.name, parentName, ent.isDirectory(), ent.isFile());
}
