import * as fs from "node:fs";
import * as fsp from "node:fs/promises";
import { pathToFileURL } from "node:url";
import { tmpdir } from "node:os";
import { join } from "node:path";

// @ts-ignore
process.emitWarning = function () {};

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_promises_rmdir_recursive_pathlike-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));

await fsp.mkdir(ROOT + "/recursive/a/b", { recursive: true });
await fsp.writeFile(ROOT + "/recursive/a/b/file.txt", "x");
await fsp.rmdir(ROOT + "/recursive", { recursive: true });
console.log("promises rmdir recursive removed:", !fs.existsSync(ROOT + "/recursive"));

const bufferDir = ROOT + "/buffer []{} !";
await fsp.mkdir(bufferDir);
await fsp.rmdir(Buffer.from(bufferDir));
console.log("promises rmdir buffer removed:", !fs.existsSync(bufferDir));

const urlDir = ROOT + "/url dir";
await fsp.mkdir(urlDir);
await fsp.rmdir(pathToFileURL(urlDir));
console.log("promises rmdir url removed:", !fs.existsSync(urlDir));
