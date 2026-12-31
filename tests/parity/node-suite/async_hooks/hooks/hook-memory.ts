// A lifecycle hook that allocates, called from many jobs or ticks that have no
// loop of their own. Memory stays level through the whole queue; the hook
// stops the program at the limit.
import { createHook } from "node:async_hooks";

const CALLS = 40_000;
const LIMIT_MB = 300;
let part = "";
let calls = 0;

function work() {
  const garbage: object[] = [];
  for (let i = 0; i < 200; i++) garbage.push({ i, calls });
  if (++calls % 1_000 === 0 && process.memoryUsage().rss > LIMIT_MB * 1048576) {
    console.log(part, "more than", LIMIT_MB, "MB");
    process.exit(1);
  }
}

async function run(name: string, event: "init" | "before", body: (done: () => void) => void) {
  part = name;
  calls = 0;
  const hook = createHook({ [event]: work }).enable();
  await new Promise<void>(body);
  hook.disable();
  console.log(name, calls >= CALLS);
}

function jobs(done: () => void) {
  let left = CALLS;
  // The job does not return the next promise, so the chain is not kept alive.
  const step = () => {
    if (--left < 0) done();
    else Promise.resolve(left).then(step);
  };
  step();
}

function ticks(done: () => void) {
  let left = CALLS;
  const step = () => (--left < 0 ? done() : process.nextTick(step));
  step();
}

await run("jobs, init", "init", jobs);
await run("jobs, before", "before", jobs);
await run("ticks, init", "init", ticks);
await run("ticks, before", "before", ticks);
