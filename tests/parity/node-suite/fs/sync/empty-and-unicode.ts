import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_empty_unicode-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
const empty = ROOT + "/empty.txt";
const unicode = ROOT + "/mañana-☕.txt";
fs.writeFileSync(empty, "");
fs.writeFileSync(unicode, "café");
console.log("empty string:", fs.readFileSync(empty, "utf8") === "");
console.log("empty buffer length:", fs.readFileSync(empty).length);
console.log("unicode exists:", fs.existsSync(unicode));
console.log("unicode read:", fs.readFileSync(unicode, "utf8"));
console.log("unicode entries:", fs.readdirSync(ROOT).slice().sort().join("|"));
