import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_watch_recursive_symlink_loop-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
fs.mkdirSync(ROOT + "/sub", { recursive: true });
fs.symlinkSync(ROOT, ROOT + "/sub/loop");

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const errors = [];
let seen = false;
const watcher = fs.watch(ROOT, { persistent: false, recursive: true }, (_eventType, filename) => {
  if (String(filename).replaceAll("\\", "/") === "sub/after.txt") seen = true;
});
watcher.on("error", (error) => errors.push(error.message));

await sleep(80);
fs.writeFileSync(ROOT + "/sub/after.txt", "one");
for (let i = 0; i < 80 && !seen; i++) await sleep(25);

watcher.close();
fs.rmSync(ROOT, { recursive: true, force: true });
console.log("watch survives a symlink loop:", seen);
console.log("errors:", errors.length);
