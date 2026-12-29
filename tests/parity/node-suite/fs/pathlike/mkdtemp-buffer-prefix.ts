import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_mkdtemp_buffer_prefix-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));

const prefix = Buffer.from(ROOT + "/tmp-");
const made = fs.mkdtempSync(prefix);
console.log("sync prefix:", made.indexOf(ROOT + "/tmp-") === 0);
console.log("sync exists:", fs.statSync(made).isDirectory());

await new Promise<void>((resolve) => {
  fs.mkdtemp(Buffer.from(ROOT + "/cb-"), {}, (err, dir) => {
    console.log("callback err null:", err === null);
    console.log("callback prefix:", dir.indexOf(ROOT + "/cb-") === 0);
    console.log("callback exists:", fs.statSync(dir).isDirectory());
    resolve();
  });
});
