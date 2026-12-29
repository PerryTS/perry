// An iterator that leaves its stream open leaves no 'error' listener on it.
import { Readable } from "node:stream";

const warnings: string[] = [];
process.on("warning", (warning) => warnings.push(warning.name));
const turn = () => new Promise<void>((resolve) => setTimeout(resolve, 5));
const uncaught = async (run: () => void) => {
  let seen = "nothing";
  const listener = (error: Error) => (seen = error.message);
  process.on("uncaughtException", listener);
  run();
  await turn();
  process.off("uncaughtException", listener);
  return seen;
};
const numbers = async function* () {
  for (let i = 0; i < 20; i++) yield i;
};

const open = Readable.from(numbers());
const seen: number[] = [];
for (let round = 0; round < 12; round++) {
  for await (const value of open.iterator({ destroyOnReturn: false })) {
    seen.push(value);
    break;
  }
}
await turn();
console.log(seen.join(), open.destroyed, open.listenerCount("error"), warnings.join());
console.log("destroyed later:", await uncaught(() => open.destroy(new Error("nobody listens"))));

const toTheEnd = Readable.from(numbers());
let sum = 0;
for await (const value of toTheEnd.iterator({ destroyOnReturn: false })) sum += value;
console.log("to the end:", sum);

// The iterator reports the error of a source that fails; nothing else does.
const failing = Readable.from((async function* () {
  yield 1;
  throw new Error("boom");
})());
console.log("fails:", await uncaught(async () => {
  try {
    for await (const value of failing.iterator({ destroyOnReturn: false })) console.log(value);
  } catch (error: any) {
    console.log("caught", error.message);
  }
}));

const destroyed = Readable.from(numbers());
for await (const _ of destroyed) break;
console.log("break destroys:", destroyed.destroyed, await uncaught(() => destroyed.destroy(new Error("late"))));

// A stream that stays open after its end has no listener left either.
for (const read of [Readable.from, (stream: Readable) => stream]) {
  const kept = new Readable({ read() {}, autoDestroy: false });
  kept.push("a");
  kept.push(null);
  let text = "";
  for await (const chunk of read(kept)) text += chunk;
  await turn();
  console.log("stays open:", text, kept.destroyed, kept.listenerCount("error"));
}
