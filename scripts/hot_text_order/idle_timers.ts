// An event loop that waits: timers, an interval, promises and microtasks,
// setImmediate; the program idles between turns and exits when the loop
// runs dry.
let ticks = 0;
const started = Date.now();
const interval = setInterval(() => {
  ticks++;
  if (ticks === 5) clearInterval(interval);
}, 20);
async function sleep(ms: number): Promise<void> { return new Promise((resolve) => setTimeout(resolve, ms)); }
async function main(): Promise<void> {
  await sleep(10);
  queueMicrotask(() => { ticks += 0; });
  await new Promise<void>((resolve) => setImmediate(resolve));
  for (let i = 0; i < 3; i++) await sleep(15);
  const timer = setTimeout(() => { throw new Error("cancelled timer ran"); }, 1000);
  clearTimeout(timer);
  timer.unref();
}
main().then(() => setTimeout(() => console.log(`idle done ${ticks >= 5} ${Date.now() - started >= 0}`), 120));
