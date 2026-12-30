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

// A delay that does not fit warns once, with the mock and without it.
let warnings = 0;
process.on("warning", (warning) => {
  if (warning.name === "TimeoutOverflowWarning") warnings++;
});
AbortSignal.timeout(2 ** 31);
await wait(20);
console.log("overflow warnings:", warnings);
