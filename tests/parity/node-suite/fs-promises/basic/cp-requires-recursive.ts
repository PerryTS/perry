import { cp, mkdir, writeFile, rm, readFile } from "node:fs/promises";
import { existsSync } from "node:fs";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = mkdtempSync(join(tmpdir(), "perry_node_suite_fs_promises_cp_requires_recursive-"));
process.on("exit", () => rmSync(ROOT, { recursive: true, force: true }));
const src = ROOT + "/src";
const dest = ROOT + "/dest";
await mkdir(src);
await writeFile(src + "/file.txt", "promises-needs-recursive");

let rejected = false;
try {
  await cp(src, dest);
} catch (_e) {
  rejected = true;
}
console.log("promises.cp without recursive rejected:", rejected);
console.log("promises.cp dest absent:", !existsSync(dest));

await cp(src, dest, { recursive: true });
console.log("promises.cp with recursive file:", await readFile(dest + "/file.txt", "utf8"));
