import * as fsp from "node:fs/promises";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = mkdtempSync(join(tmpdir(), "perry_node_suite_fs_promises_readdir_recursive_chmod-"));
process.on("exit", () => rmSync(ROOT, { recursive: true, force: true }));
await fsp.mkdir(ROOT + "/a/b", { recursive: true });
await fsp.writeFile(ROOT + "/a/b/two.txt", "two");
await fsp.writeFile(ROOT + "/one.txt", "one");
const names = await fsp.readdir(ROOT, { recursive: true });
console.log("promises recursive:", names.sort().join(","));
await fsp.chmod(ROOT + "/one.txt", 0o600);
const st = await fsp.stat(ROOT + "/one.txt");
console.log("promises chmod mode:", (st.mode & 0o777).toString(8));
