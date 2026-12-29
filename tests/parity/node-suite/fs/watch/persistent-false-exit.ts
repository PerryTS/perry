import * as fs from "node:fs";
import { watch as promisesWatch } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_watch_persistent_false-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
const file = ROOT + "/file.txt";
fs.writeFileSync(file, "watch");

fs.watch(ROOT, { persistent: false }, () => {});
fs.watchFile(file, { persistent: false, interval: 20 }, () => {});
promisesWatch(ROOT, { persistent: false });

console.log("watch persistent false exits:", true);
