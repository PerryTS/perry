// The compiler copies a small function into its callers, and a closure in it
// with it. The closure reads a binding that is declared later: each copy that
// runs before the declaration throws, also in a closure that suspends.
function p(label: string, f: () => unknown): void {
  try { console.log(label, "value", String(f())); } catch (e) { console.log(label, String(e)); }
}
function all(when: string): void {
  p(when + " const", () => readConst());
  p(when + " let", () => readLet());
  p(when + " class", () => readClass());
  p(when + " new", () => make());
  p(when + " new in a generator", () => makeInGenerator());
  p(when + " const in a generator", () => readInGenerator());
  p(when + " nested closures", () => nested());
  p(when + " a returned closure", () => returned()());
  p(when + " a callback", () => callback());
  p(when + " a write", () => write());
}

all("early");
p("once", () => readConst());
const early = suspended();
const rate = 3;
let count = 4;
class Order { total = 5; static unit = "EUR"; }
all("late");
p("once", () => readConst());

function readConst() { return (() => rate)(); }
function readLet() { return (() => count)(); }
function readClass() { return (() => Order.unit)(); }
function make() { return (() => new Order().total)(); }
function makeInGenerator() { return [...(function* () { yield new Order().total; })()][0]; }
function readInGenerator() { return [...(function* () { yield rate; })()][0]; }
function nested() { return (() => (() => new Order().total + rate)())(); }
function returned() { return () => new Order().total; }
function callback() { return [1, 2].map((n) => n * rate).join(); }
function write() { return (() => { count = 4; return count; })(); }

// The closures that suspend: what each gives when it has settled.
function suspended() {
  const settle = (p: Promise<unknown>) => p.then((v) => "value " + String(v), String);
  return [
    settle(asyncConst()), settle(asyncLet()), settle(asyncNew()), settle(asyncStore()),
    settle(asyncAfter()), settle(asyncCallback()), settle(asyncGenerator()),
  ];
}
function asyncConst() { return (async () => rate + (await step(1)))(); }
function asyncLet() { return (async () => count + (await step(1)))(); }
function asyncNew() { return (async () => { const order = new Order(); await step(1); return order.total; })(); }
function asyncStore() { return (async () => { count = await step(4); return count; })(); }
function asyncAfter() { return (async () => { await step(1); return rate + new Order().total; })(); }
function asyncCallback() { return Promise.all([1, 2].map(async (n) => rate * (await step(n)))); }
function asyncGenerator() {
  return (async () => { for await (const n of (async function* () { yield new Order().total; })()) return n; })();
}
async function step(n: number) { return n; }

(async () => {
  for (const result of early) console.log("early suspended", await result);
  for (const result of suspended()) console.log("late suspended", await result);
})();
