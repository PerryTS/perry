import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const dir = fs.mkdtempSync(join(tmpdir(), "perry-dirent-"));
process.on("exit", () => fs.rmSync(dir, { recursive: true, force: true }));
fs.writeFileSync(dir + "/file.txt", "");
const ents = fs.readdirSync(dir, { withFileTypes: true });
console.log("entry[0] typeof:", typeof ents[0]);
console.log("entry[0] is string:", typeof ents[0] === "string");
console.log("entry[0].isFile type:", typeof (ents[0] as any).isFile);

// Without options should still return strings
const names = fs.readdirSync(dir);
console.log("default entry typeof:", typeof names[0]);
