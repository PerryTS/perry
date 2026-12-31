// parity-gc: stress
// The callback of `exec` leaves the record of the child before the listener of
// the abort signal is taken off and the async hooks run: only the runtime
// holds it then.
import { exec } from "node:child_process";
import { createHook } from "node:async_hooks";

const kept: unknown[] = [];
let filled = 0;

function fill(): void {
  for (let i = 0; i < 300; i++) kept.push({ i, text: "filler " + i, list: [i, i + 1] });
  if (kept.length > 6000) kept.length = 0;
  filled++;
}

function start(name: string, ...next: string[]): void {
  const told = { name, words: [name, name + "!"] };
  const { signal } = new AbortController();
  exec("echo " + name, { signal }, (error, stdout) => {
    console.log(told.words.join(" "), error, stdout.trim());
    if (next.length) start(next[0], ...next.slice(1));
  });
}

createHook({ before: fill, after: fill }).enable();
start("one", "two", "three");
process.on("exit", () => console.log("filled", filled > 0));
