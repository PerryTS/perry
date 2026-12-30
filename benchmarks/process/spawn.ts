// sizes: 20 120
// operation: one child process started and its output read
import { execFile } from "node:child_process";
import { promisify } from "node:util";
const N = Number(process.argv[2] ?? 1);
const run = promisify(execFile);
let sum = 0;
for (let i = 0; i < N; i++) sum += (await run("/bin/echo", ["hello " + (i % 10)])).stdout.length;
console.log(sum);
