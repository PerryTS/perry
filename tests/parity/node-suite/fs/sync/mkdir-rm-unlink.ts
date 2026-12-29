import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_mkdir-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
fs.mkdirSync(ROOT + "/child");
fs.writeFileSync(ROOT + "/child/a.txt", "x");
console.log("child exists:", fs.existsSync(ROOT + "/child"));
fs.unlinkSync(ROOT + "/child/a.txt");
console.log("file gone:", !fs.existsSync(ROOT + "/child/a.txt"));
fs.rmdirSync(ROOT + "/child");
console.log("dir gone:", !fs.existsSync(ROOT + "/child"));
