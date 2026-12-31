// A synchronous call returns once it has ended its child, also when a process
// that child started lives on with the output pipe open.
import { spawnSync } from "node:child_process";

// It closes by itself: nothing else ends it on Windows.
const writer = "setTimeout(() => {}, 5000)";
const child = `require('child_process').spawn(process.execPath, ['-e', ${JSON.stringify(writer)}], { stdio: 'inherit' });process.stdout.write('out')`;

const begun = Date.now();
const run = spawnSync("node", ["-e", child], { timeout: 1500, encoding: "utf8" });
console.log(run.status, run.signal, (run.error as any)?.code, JSON.stringify(run.stdout));
console.log("returned before the writer ended:", Date.now() - begun < 4000);
