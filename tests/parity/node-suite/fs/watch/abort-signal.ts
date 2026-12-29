import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_watch_abort-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const controller = new AbortController();
let events = 0;

const watcher = fs.watch(
  ROOT,
  { persistent: false, signal: controller.signal },
  () => {
    events++;
  },
);

controller.abort();
fs.writeFileSync(ROOT + "/after-abort.txt", "x");
await sleep(120);
watcher.close();

console.log("watch abort stops:", events === 0);
