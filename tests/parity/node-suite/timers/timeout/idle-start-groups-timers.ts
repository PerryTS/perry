// Next.js gives the timers of one render the start of the first of them, so
// that no immediate runs between them (app-render-scheduling).
const spin = (ms: number) => {
  const end = performance.now() + ms;
  while (performance.now() < end) {}
};

const probe: any = setTimeout(() => {}, 50);
console.log("in", "_idleStart" in probe, typeof probe._idleStart, Number.isInteger(probe._idleStart));
clearTimeout(probe);
const immediate: any = setImmediate(() => {});
console.log("immediate", "_idleStart" in immediate);
clearImmediate(immediate);

const log: string[] = [];
const first: any = setTimeout(() => {
  log.push("first");
  setImmediate(() => log.push("immediate"));
}, 20);
spin(5);
const second: any = setTimeout(() => log.push("second"), 20);
console.log("later start", second._idleStart > first._idleStart);
second._idleStart = first._idleStart;
console.log("one start", second._idleStart === first._idleStart);

const interval: any = setInterval(() => {}, 1000);
console.log("interval", typeof interval._idleStart);
clearInterval(interval);

setTimeout(() => console.log(log.join(" ")), 100);
