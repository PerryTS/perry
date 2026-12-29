import * as fs from "node:fs";
import { spawn } from "perry/thread";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_threaded_fd_semantics_worker_returned-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));

const path = ROOT + "/input.txt";
fs.writeFileSync(path, "worker");

function openOnWorker(filename: string) {
  return spawn(() => fs.openSync(filename, "r"));
}
const workerFd = await openOnWorker(path);
let mainFstat = "ok";
try {
  fs.fstatSync(workerFd);
} catch (e: any) {
  mainFstat = `${e.code}:${e.syscall}`;
}

console.log("worker returned fd type:", typeof workerFd);
console.log("worker returned fd main fstat:", mainFstat);
