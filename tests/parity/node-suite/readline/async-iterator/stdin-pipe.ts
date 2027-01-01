// parity-gc: stress
// `for await (const line of rl)` over `readline.createInterface({ input:
// process.stdin })` when stdin is a pipe.
//
// Perry fed the async iterator only from custom input streams: the stdin
// interface's lines went to the `'line'` / `'close'` callbacks alone, so the
// iterator never received a line, stdin EOF never ended it, and nothing kept
// the event loop alive for its pending `next()`. The program printed nothing
// and exited 0. Node treats the iterator as one more `'line'` listener that
// buffers lines arriving before `next()` and ends on `'close'`.
//
// The parity runner gives a fixture no stdin, so this test re-spawns itself
// with a pipe on the child's stdin and drives each shape in a child role:
//   burst   - every line in one write, then EOF (lines buffer before next())
//   trickle - spaced writes (next() waits on an empty buffer)
//   tail    - a last line without a newline, flushed at EOF
//   close   - rl.close() inside the loop ends the iteration
import { spawn } from "node:child_process";
import * as readline from "node:readline";

const ROLE_ENV = "PERRY_RLASYNC_STDIN_ROLE";
const role = process.env[ROLE_ENV] ?? "";

async function child(): Promise<void> {
  const rl = readline.createInterface({ input: process.stdin });
  let n = 0;
  for await (const line of rl) {
    n += 1;
    console.log(role + " line " + n + ": [" + line + "]");
    if (role === "close" && n === 1) rl.close();
  }
  console.log(role + " done after " + n);
}

function runRole(name: string, parts: string[]): Promise<void> {
  return new Promise<void>((resolve) => {
    const childArgs = [...process.execArgv, ...process.argv.slice(1)];
    const c = spawn(process.execPath, childArgs, {
      env: { ...process.env, [ROLE_ENV]: name },
      stdio: ["pipe", "inherit", "inherit"],
    });
    c.on("exit", (code) => {
      console.log(name + " exit: " + code);
      resolve();
    });
    let i = 0;
    const step = () => {
      if (i >= parts.length) {
        c.stdin!.end();
        return;
      }
      c.stdin!.write(parts[i]);
      i += 1;
      setTimeout(step, 100);
    };
    if (name === "trickle") step();
    else c.stdin!.end(parts.join(""));
  });
}

if (role !== "") {
  child();
} else {
  (async () => {
    await runRole("burst", ["a\n", "b\n", "c\n"]);
    await runRole("trickle", ["one\n", "two\n", "three\n"]);
    await runRole("tail", ["x\r\n", "y"]);
    await runRole("close", ["p\nq\nr\n"]);
  })();
}
