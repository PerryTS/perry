// Performance, PerformanceObserver, PerformanceEntry and
// PerformanceObserverEntryList methods are class methods: no own
// `prototype`, and `new` throws. markResourceTiming, eventLoopUtilization
// and timerify are ordinary functions in Node and keep theirs.
import { performance, PerformanceObserver, PerformanceEntry, PerformanceObserverEntryList } from "node:perf_hooks";
const rows: [string, any][] = [
  ["Performance", Object.getPrototypeOf(performance)],
  ["PerformanceObserver", PerformanceObserver.prototype],
  ["PerformanceEntry", PerformanceEntry.prototype],
  ["PerformanceObserverEntryList", PerformanceObserverEntryList.prototype],
];
for (const [name, proto] of rows) {
  for (const k of Object.getOwnPropertyNames(proto).sort()) {
    const d = Object.getOwnPropertyDescriptor(proto, k)!;
    if (k === "constructor" || typeof d.value !== "function") continue;
    let threw = "no";
    if (!Object.hasOwn(d.value, "prototype")) {
      try { new (d.value as any)(); } catch (e: any) { threw = e instanceof TypeError ? "TypeError" : "other"; }
    }
    console.log(name, k, Object.hasOwn(d.value, "prototype"), threw);
  }
}
console.log("now", Object.hasOwn(performance.now, "prototype"), typeof performance.now());
