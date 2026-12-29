import * as fsp from "node:fs/promises";
import { pathToFileURL } from "node:url";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = mkdtempSync(join(tmpdir(), "perry_node_suite_fs_promises_access_mode_pathlike-"));
process.on("exit", () => rmSync(ROOT, { recursive: true, force: true }));
const file = ROOT + "/script.sh";
await fsp.writeFile(file, "#!/bin/sh\nexit 0\n");
await fsp.chmod(file, 0o755);

await fsp.access(Buffer.from(file), 4 | 1);
console.log("promises access buffer rx ok:", true);
await fsp.access(pathToFileURL(file), 2);
console.log("promises access url writable:", true);
