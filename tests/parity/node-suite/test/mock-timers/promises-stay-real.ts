// mock.timers replaces the callback timers. The node:timers/promises
// functions of an import keep their real clock: they settle without a tick().
import { mock } from "node:test";
import * as promises from "node:timers/promises";
import { setImmediate as immediate, scheduler, setTimeout as wait } from "node:timers/promises";

let ticks = 0;
mock.timers.enable({ apis: ["setTimeout", "setImmediate", "setInterval"] });
setTimeout(() => ticks++, 1);
console.log(await wait(5, "wait"));
console.log(await immediate("immediate"));
console.log(await scheduler.wait(5));
console.log(await promises.setTimeout(5, "namespace"));
for await (const value of promises.setInterval(5, "interval")) {
  console.log(value);
  break;
}
// An abort clears the real timer.
const controller = new AbortController();
const aborted = wait(60_000, "never", { signal: controller.signal });
controller.abort();
console.log(await aborted.catch((error: any) => error.name));
console.log("mocked callback, before and after tick():", ticks);
mock.timers.tick(1);
console.log(ticks);
mock.timers.reset();
console.log("done");
