import * as fsp from "node:fs/promises";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = mkdtempSync(join(tmpdir(), "perry_node_suite_fs_promises_filehandle_read_write-"));
process.on("exit", () => rmSync(ROOT, { recursive: true, force: true }));
const p = ROOT + "/file.txt";

const wh = await fsp.open(p, "w+");
const wr = await wh.write("abcdef");
console.log("fh write bytes:", wr.bytesWritten);
console.log("fh write buffer:", wr.buffer);
await wh.close();

const rh = await fsp.open(p, "r");
const buf = Buffer.alloc(4);
const rr = await rh.read(buf, 0, 4, 2);
console.log("fh read bytes:", rr.bytesRead);
console.log("fh read same buffer:", rr.buffer === buf);
console.log("fh read text:", buf.toString("utf8"));
await rh.close();
