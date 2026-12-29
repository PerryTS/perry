import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_buffer-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
const p = ROOT + "/buf.txt";
fs.writeFileSync(p, "buffer-data");
const data = fs.readFileSync(p);
console.log("buffer isBuffer:", Buffer.isBuffer(data));
console.log("buffer length:", data.length);
console.log("buffer text:", data.toString("utf8"));
