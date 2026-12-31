// parity-gc: stress
// The callback of `exec` leaves the record of the child before the listener of
// the abort signal is taken off and the async hooks run: only the runtime
// holds it then.
import { exec } from "node:child_process";
import { createHook } from "node:async_hooks";

const kept: unknown[] = [];
const lines: string[] = [];
let filled = 0;

function fill(): void {
  for (let i = 0; i < 300; i++) kept.push({ i, text: "filler " + i, list: [i, i + 1] });
  if (kept.length > 6000) kept.length = 0;
  filled++;
}

function start(name: string): void {
  const told = { name, words: [name, name + "!"] };
  const { signal } = new AbortController();
  exec("echo " + name, { signal }, (error, stdout) => {
    lines.push([told.words.join(" "), String(error), stdout.trim()].join(" "));
  });
}

createHook({ before: fill, after: fill }).enable();
start("one");
setTimeout(() => start("two"), 300);
setTimeout(() => start("three"), 600);
// The children may end in any order.
process.on("exit", () => console.log(lines.sort().join("\n"), "filled", filled > 0));
