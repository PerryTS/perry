// A timer ends with its callback: before the microtasks of it, and before a
// listener of 'uncaughtException' hears of its throw. A refresh from there on
// makes it a new async resource with a new number.
import { createHook } from "node:async_hooks";

const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));
const events: string[] = [];
const ids: number[] = [];
const note = (name: string) => (id: number) => {
  if (ids.includes(id)) events.push(name + ids.indexOf(id));
};
// Only the timers that a part makes while `watched` are told of.
let watched: any;
const hook = createHook({
  init(id, type, _trigger, resource) {
    if (type !== "Timeout" || (watched && resource !== watched)) return;
    ids.push(id);
    note("init")(id);
  },
  before: note("before"),
  after: note("after"),
  destroy: note("destroy"),
});

async function part(name: string, make: () => any, later?: (timer: any) => void) {
  events.length = ids.length = 0;
  watched = undefined;
  hook.enable();
  const timer = (watched = make());
  const number = +timer;
  await wait(40);
  if (later) {
    later(timer);
    await wait(40);
  }
  hook.disable();
  console.log(`${name}: ${events.join(" ")}, ${+timer === number ? "same" : "new"} number`);
}

await part("left alone", () => setTimeout(() => {
  events.push("run");
  queueMicrotask(() => events.push("microtask"));
}, 2));
for (const [name, queue] of [
  ["microtask", (f) => queueMicrotask(f)],
  ["tick", (f) => process.nextTick(f)],
  ["await", async (f) => { await null; f(); }],
] as [string, (f: () => void) => void][]) {
  await part(name, () => {
    let runs = 0;
    const timer = setTimeout(() => {
      events.push("run");
      if (++runs === 1) queue(() => timer.refresh());
    }, 2);
    return timer;
  });
}
await part("in the callback", () => {
  let runs = 0;
  const timer = setTimeout(() => {
    events.push("run");
    if (++runs === 1) timer.refresh();
  }, 2);
  return timer;
});
await part("in a later turn", () => setTimeout(() => events.push("run"), 2), (timer) => timer.refresh());

let thrower: any;
process.on("uncaughtException", (error) => {
  events.push(error.message);
  thrower.refresh();
});
await part("listener", () => {
  let runs = 0;
  thrower = setTimeout(() => {
    events.push("run");
    if (++runs === 1) throw new Error("thrown");
  }, 2);
  return thrower;
});

// The number it had before names nothing any more.
let runs = 0;
const numbered = setTimeout(() => runs++, 2);
const old = +numbered;
await wait(20);
numbered.refresh();
clearTimeout(old);
await wait(20);
console.log("old number", runs);

// The start of the last run stays readable.
const started: any = setTimeout(() => {
  const start = started._idleStart;
  queueMicrotask(() => console.log("_idleStart", started._idleStart === start));
}, 2);
await wait(20);
console.log("_idleStart", typeof started._idleStart);
