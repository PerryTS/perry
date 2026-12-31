// The `after` event of a callback comes before its microtasks, for an immediate,
// an interval and a native completion as for a timeout.
import { createHook } from "node:async_hooks";
import { stat } from "node:fs";

const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));
const events: string[] = [];
let wanted = "";
let id = 0;
const note = (name: string) => (which: number) => {
  if (which === id) events.push(name);
};
const hook = createHook({
  init(which, type) {
    if (type !== wanted) return;
    wanted = "";
    id = which;
  },
  before: note("before"),
  after: note("after"),
  destroy: note("destroy"),
});

async function part(type: string, make: (run: () => void) => void) {
  events.length = id = 0;
  wanted = type;
  hook.enable();
  make(() => {
    events.push("run");
    queueMicrotask(() => events.push("microtask"));
    process.nextTick(() => events.push("tick"));
  });
  await wait(60);
  hook.disable();
  console.log(`${type}: ${events.join(" ")}`);
}

await part("Timeout", (run) => setTimeout(run, 2));
await part("Immediate", (run) => setImmediate(run));
await part("Timeout", (run) => {
  let ticks = 0;
  const interval = setInterval(() => {
    run();
    if (++ticks === 2) clearInterval(interval);
  }, 2);
});
await part("FSREQCALLBACK", (run) => stat(".", run));
