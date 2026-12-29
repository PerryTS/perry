import * as fsp from "node:fs/promises";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = mkdtempSync(join(tmpdir(), "perry_node_suite_fs_promises_write_append_flush_options-"));
process.on("exit", () => rmSync(ROOT, { recursive: true, force: true }));

const path = ROOT + "/promises.txt";
await fsp.writeFile(path, "write", { flush: true });
await fsp.appendFile(path, "-append", { flush: true });
console.log("promises write append flush content:", await fsp.readFile(path, "utf8"));

const fh = await fsp.open(ROOT + "/filehandle.txt", "w+");
await fh.writeFile("first", { flush: true });
await fh.writeFile("-second", { flush: true });
await fh.close();
console.log("promises filehandle writeFile keeps position:", await fsp.readFile(ROOT + "/filehandle.txt", "utf8"));
