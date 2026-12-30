// AbortSignal.timeout is an API of its own in mock.timers: enable() without
// a list includes it, and the mock of setTimeout leaves it real.
import { mock } from "node:test";
import { setTimeout as wait } from "node:timers/promises";

for (const options of [{ apis: ["setTimeout"] }, { apis: ["AbortSignal.timeout"] }, undefined]) {
  mock.timers.enable(options as any);
  const signal = AbortSignal.timeout(5);
  const long = AbortSignal.timeout(60_000);
  await wait(100);
  console.log(JSON.stringify(options), "before tick():", signal.aborted, long.aborted);
  mock.timers.tick(5);
  console.log("after:", signal.aborted, long.aborted);
  mock.timers.reset();
}
