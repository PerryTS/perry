// A const that holds a Math function is read by each call through it, also in the body
// of a generator or an async function, before and after a `yield` or an `await`.
const log: string[] = [];
const arg = (n: number): number => { log.push(String(n)); return n; };
const later = async (n: number): Promise<number> => { log.push("<" + n); await null; log.push(n + ">"); return n; };
const drain = (steps: Iterator<unknown>): unknown => {
  const seen: unknown[] = [];
  for (let step = steps.next(); ; step = steps.next(step.value)) { seen.push(step.value); if (step.done) return seen.join(); }
};

const forms: [string, () => unknown][] = [
  ["generator", () => drain(plain())], ["generator, yield before", () => drain(yieldBefore())],
  ["generator, yield between", () => drain(yieldBetween())], ["generator, yield in argument", () => drain(yieldArgument())],
  ["generator, loop", () => drain(yieldLoop())], ["generator, closure", () => drain(yieldClosure())],
  ["async", noAwait], ["async, await before", awaitBefore], ["async, await between", awaitBetween],
  ["async, await in argument", awaitArgument], ["async, loop", awaitLoop], ["async, closure", awaitClosure],
  ["async generator", asyncSteps],
];
type Result = [string, Promise<unknown>, string];
const start = ([name, f]: [string, () => unknown]): Result => {
  const out = new Promise((resolve) => resolve(f())).catch((e) => (e as Error).name + ": " + (e as Error).message);
  return [name, out, log.splice(0).join(" ")];
};
const report = async (when: string, [name, out, first]: Result) => {
  const value = await out;
  console.log(when, name, "|", value, "|", first, "|", log.splice(0).join(" "));
};
const early = forms.map(start);

const max = Math.max;
const min = Math.min;

function* plain() { return max(arg(1), arg(2)); }
function* yieldBefore(): Generator<any, any, any> { const a = yield 5; return max(a, arg(2)); }
function* yieldBetween(): Generator<any, any, any> { const a = max(arg(1), arg(2)); const b = yield a; return min(b, arg(9)); }
function* yieldArgument(): Generator<any, any, any> { return max(arg(1), yield 7); }
function* yieldLoop(): Generator<any, any, any> { let n = 0; for (let i = 0; i < 3; i++) n = max(n, yield i * 2); return n; }
function* yieldClosure(): Generator<any, any, any> { const pick = (a: number) => min(a, 3); yield 1; return pick(arg(4)); }
async function noAwait() { return max(arg(1), arg(2)); }
async function awaitBefore() { const a = await later(5); return max(a, arg(2)); }
async function awaitBetween() { const a = max(arg(1), arg(2)); const b = await later(a); return min(b, arg(9)); }
async function awaitArgument() { return max(arg(1), await later(7)); }
async function awaitLoop() { let n = 0; for (let i = 0; i < 3; i++) n = max(n, await later(i)); return n; }
async function awaitClosure() { const pick = (a: number) => min(a, 3); await null; return pick(arg(4)); }
async function* steps() { yield max(arg(1), arg(2)); yield min(await later(3), arg(4)); }
async function asyncSteps() { const seen: number[] = []; for await (const n of steps()) seen.push(n); return seen.join(); }
class Range {
  low: number;
  high: number;
  constructor(low: number, high: number) { this.low = low; this.high = high; }
  async clamp(n: number) { return max(this.low, min(await later(n), this.high)); }
}

// The declaration of a `switch` case that did not run.
async function skipped(op: number) {
  await null;
  switch (op) {
    case 0: const pow = Math.pow; return pow(arg(2), await later(3));
    default: return pow(arg(2), arg(3));
  }
}

async function main() {
  // A body that awaits first resumes after the declaration: it may not throw.
  await Promise.all(early.map(([, out]) => out));
  log.length = 0;
  for (const result of early) await report("before", result);
  for (const form of forms) await report("after", start(form));
  await report("after", start(["method", () => new Range(1, 9).clamp(12)]));
  for (const op of [0, 1]) await report("switch", start(["async " + op, () => skipped(op)]));
}
main();
