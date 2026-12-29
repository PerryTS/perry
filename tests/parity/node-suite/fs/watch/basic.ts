import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_watch-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
const p = ROOT + "/file.txt";
fs.writeFileSync(p, "watch");

const watcher = fs.watch(p, () => {});
console.log("watch close type:", typeof watcher.close);
console.log("watch ref type:", typeof watcher.ref);
console.log("watch unref type:", typeof watcher.unref);
watcher.unref();
watcher.ref();
watcher.close();

const statWatcher = fs.watchFile(p, { interval: 10 }, () => {});
console.log("watchFile ref type:", typeof statWatcher.ref);
console.log("watchFile unref type:", typeof statWatcher.unref);
statWatcher.unref();
statWatcher.ref();
fs.unwatchFile(p);
console.log("unwatchFile done:", true);
