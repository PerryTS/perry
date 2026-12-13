// The global key `performance` is an accessor pair (get/set). This program
// never reflects over globalThis, so the realm reach stays partial: naming
// the key alone must birth both accessor functions with the key.
import { performance as imported } from "node:perf_hooks";

console.log(typeof performance.now());
console.log(performance === imported);
console.log(typeof performance.timeOrigin);
console.log(performance.now() >= 0);

const saved = globalThis.performance;
(globalThis as any).performance = 42;
console.log(globalThis.performance as any);
(globalThis as any).performance = saved;
console.log(globalThis.performance === imported);
