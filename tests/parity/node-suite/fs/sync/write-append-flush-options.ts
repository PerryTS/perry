import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_write_append_flush_options-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));

const syncPath = ROOT + "/sync.txt";
fs.writeFileSync(syncPath, "write", { flush: true });
fs.appendFileSync(syncPath, "-append", { flush: true });
console.log("write append sync flush content:", fs.readFileSync(syncPath, "utf8"));

fs.writeFileSync(syncPath, "reset", { flush: false });
fs.appendFileSync(syncPath, "-no-flush", { flush: null });
console.log("write append sync no flush content:", fs.readFileSync(syncPath, "utf8"));
