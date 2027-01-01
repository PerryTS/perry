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

const timed = (label: string, script: string, options: any) => {
  const begun = Date.now();
  const run = spawnSync("node", ["-e", script], { encoding: "utf8", ...options });
  const waited = Date.now() - begun >= 4000;
  console.log(label, run.status, run.signal, (run.error as any)?.code, run.stdout.length, run.stderr.length, waited);
};
const start = (code: string, options: string) =>
  `require('child_process').spawn(process.execPath, ['-e', ${JSON.stringify(code)}], ${options})`;
const left = "{ stdio: 'inherit', detached: true }";

timed("maxBuffer", `${start(writer, left)};process.stdout.write('x'.repeat(40));setInterval(() => {}, 1000)`, { maxBuffer: 10 });

// The child has exited by itself: its status stays, and the limits still end the call.
timed("exited, timeout", `${start(writer, left)}.unref();process.exitCode = 5`, { timeout: 1500 });
const late = `setTimeout(() => process.stdout.write('x'.repeat(40)), 1000);${writer}`;
timed("exited, maxBuffer", `${start(late, left)}.unref();process.exitCode = 5`, { maxBuffer: 10 });

// The process left behind holds stdin too, and reads nothing of it.
timed("input", `${start(writer, left)};setInterval(() => {}, 1000)`, { timeout: 1500, input: "x".repeat(1_000_000) });

// `maxBuffer` counts all the pipes together. The child may exit before it is ended.
const sum = spawnSync("node", ["-e", "process.stdout.write('12345678');process.stderr.write('12345678')"], { maxBuffer: 10 });
console.log("sum", (sum.error as any)?.code);
