import { promisify } from "node:util";
import timers, { setImmediate as immediate, setTimeout as timeout } from "node:timers";

const report = (name: string, p: Promise<unknown>) =>
  p.then(
    (v) => console.log(name, v),
    (e: any) => console.log(name, e.name, e.message),
  );

const sleep: any = promisify(setTimeout);
console.log(promisify(sleep) === sleep);
await report("setTimeout", promisify(setTimeout)(1));
await report("setTimeout value", (promisify(setTimeout) as any)(1, "v"));
await report("setImmediate", (promisify(setImmediate) as any)("x"));
await report("timers.setTimeout", (promisify(timeout) as any)(1, "t"));
await report("timers.setImmediate", (promisify(immediate) as any)("i"));
await report("timers default", (promisify(timers.setTimeout) as any)(1, "d"));
await report(
  "abort",
  (promisify(setTimeout) as any)(1000, "never", { signal: AbortSignal.abort() }),
);
