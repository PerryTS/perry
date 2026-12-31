// Writing _idleStart in timer callbacks neither repeats a timer nor holds back
// the others.
const spin = (ms: number) => {
  const end = performance.now() + ms;
  while (performance.now() < end) {}
};
const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));

// An interval that writes its own start keeps its period, and others run.
for (const [name, start] of [["zero", () => 0], ["same", (t: any) => t._idleStart], ["earlier", (t: any) => t._idleStart - 50], ["later", (t: any) => t._idleStart + 1e6]] as [string, (t: any) => number][]) {
  let ticks = 0;
  const interval: any = setInterval(() => {
    ticks++;
    interval._idleStart = start(interval);
    if (ticks > 1000) clearInterval(interval);
  }, 50);
  let other = false;
  setTimeout(() => (other = true), 70);
  await wait(330);
  clearInterval(interval);
  console.log(name, ticks >= 2 && ticks <= 7 ? "keeps its period" : `ticks ${ticks}`, other);
}

// A timer made in a callback with an old start waits for the next turn, and
// the timers that are already due run before it.
const log: string[] = [];
setTimeout(() => {
  log.push("a");
  setImmediate(() => log.push("immediate"));
  const c: any = setTimeout(() => log.push("c"), 50);
  c._idleStart = -1000;
}, 5);
setTimeout(() => log.push("b"), 6);
spin(20);
await wait(150);
console.log(log.join());

// A microtask of the interval's callback runs after the new start: its write counts.
let runs = 0;
const later: any = setInterval(() => {
  runs++;
  queueMicrotask(() => (later._idleStart += 1e6));
}, 20);
await wait(120);
clearInterval(later);
console.log("microtask", runs);
