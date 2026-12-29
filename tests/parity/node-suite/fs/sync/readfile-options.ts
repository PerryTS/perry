import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_readfile_options-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
const p = ROOT + "/file.txt";
fs.writeFileSync(p, "read options");

const text = fs.readFileSync(p, { encoding: "utf8", flag: "r" });
console.log("object encoding:", text);

const bufferFromNull = fs.readFileSync(p, { encoding: null, flag: "r" });
console.log("object null isBuffer:", Buffer.isBuffer(bufferFromNull));
console.log("object null text:", bufferFromNull.toString("utf8"));

const bufferFromFlagOnly = fs.readFileSync(p, { flag: "r" });
console.log("flag only isBuffer:", Buffer.isBuffer(bufferFromFlagOnly));
console.log("flag only text:", bufferFromFlagOnly.toString("utf8"));

const trunc = fs.readFileSync(p, { encoding: "utf8", flag: "w+" });
console.log("w+ trunc read length:", trunc.length);
console.log("w+ size:", fs.statSync(p).size);
