// Lazy realm step 3: globalThis.performance and node:perf_hooks name one object.
import { performance as ph, PerformanceObserver as PO } from "node:perf_hooks";
const g: any = globalThis;
console.log("same", ph === performance, ph === g.performance, PO === g.PerformanceObserver);
console.log("chain", Object.getPrototypeOf(ph) === Performance.prototype, ph instanceof EventTarget);
console.log("now", typeof ph.now(), ph.now() >= 0);
