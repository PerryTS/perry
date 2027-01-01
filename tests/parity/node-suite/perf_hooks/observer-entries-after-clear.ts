// parity-gc: stress
// The observer of marks runs first and clears the measures: the entries that
// wait for the observer of measures are held by the runtime alone.
import { PerformanceObserver, performance } from "node:perf_hooks";
const long = (c: string, i: number) => c.repeat(40) + i;
let kept: string[] = [];
const first = new PerformanceObserver((list) => {
  console.log("first", list.getEntries().length);
  performance.clearMeasures();
  kept = [];
  for (let i = 0; i < 64; i++) kept.push(long("z", i));
});
const second = new PerformanceObserver((list) => {
  for (const entry of list.getEntries()) console.log("second", entry.name, (entry as any).detail.text);
  first.disconnect();
  second.disconnect();
});
first.observe({ entryTypes: ["mark"] });
second.observe({ entryTypes: ["measure"] });
for (let i = 0; i < 4; i++) {
  performance.mark("m" + i);
  performance.measure("n" + i, { start: 0, end: 1, detail: { text: long("d", i) } });
}
const third = new PerformanceObserver(() => {});
third.observe({ entryTypes: ["mark"] });
for (let i = 0; i < 4; i++) performance.mark("t" + i, { detail: { text: long("e", i) } });
performance.clearMarks();
for (const entry of third.takeRecords()) console.log("taken", entry.name, (entry as any).detail.text);
third.disconnect();
