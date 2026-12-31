// Writing _idleStart at unusual times and with unusual numbers.
const spin = (ms: number) => {
  const end = performance.now() + ms;
  while (performance.now() < end) {}
};
const log: string[] = [];
const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));

// A timer that is firing does not run again.
const firing: any = setTimeout(() => {
  log.push("firing");
  firing._idleStart = firing._idleStart + 1;
  firing._idleStart = 0;
}, 5);
await wait(40);

// A cleared timer stays cleared.
const cleared: any = setTimeout(() => log.push("CLEARED RAN"), 5);
clearTimeout(cleared);
cleared._idleStart = 0;
await wait(40);

// A timer with an early start, also below zero, runs once.
const early: any = setTimeout(() => log.push("negative"), 30);
early._idleStart = -1e9;
await wait(80);
const fraction: any = setTimeout(() => log.push("fraction"), 20);
fraction._idleStart = fraction._idleStart + 0.5;
await wait(80);

// A start reads back as it was written, so a shift can be undone.
const shifted: any = setTimeout(() => log.push("shifted"), 25);
const original = shifted._idleStart;
for (const shift of [1e6, 1e13, 0.5]) {
  shifted._idleStart -= shift;
  console.log("reads back", shifted._idleStart === original - shift);
  shifted._idleStart += shift;
  shifted._idleStart += shift;
  console.log("reads back", shifted._idleStart === original + shift);
  shifted._idleStart = original;
}
await wait(80);

// refresh() starts the delay again, whatever was written before.
const again: any = setTimeout(() => log.push("refreshed"), 30);
const begun = again._idleStart;
again._idleStart = begun - 1000;
spin(3);
again.refresh();
console.log("refresh sets a new start", again._idleStart > begun);
await wait(100);

// A start far in the future: the timer waits and can be cleared.
const far: any = setTimeout(() => log.push("FAR RAN"), 5);
far._idleStart = 1e15;
await wait(40);
clearTimeout(far);
const huge: any = setTimeout(() => log.push("HUGE RAN"), 5);
huge._idleStart = Number.MAX_VALUE;
await wait(40);
clearTimeout(huge);
console.log(log.join("\n"));
