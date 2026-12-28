// The compiler copies a small function into its callers, and a closure in it with
// it. The closure reads a class that is declared later: each copy that runs before
// the declaration throws, also in a closure that suspends.
function p(label: string, f: () => unknown): void {
  try { console.log(label, "value", String(f())); } catch (e) { console.log(label, String(e)); }
}
function all(when: string): void {
  p(when + " static field", () => readClass());
  p(when + " new", () => make());
  p(when + " new in a generator", () => makeInGenerator());
  p(when + " nested closures", () => nested());
  p(when + " a returned closure", () => returned()());
}

all("early");
p("once", () => make());
const early = suspended();
class Order { total = 5; static unit = "EUR"; }
all("late");
p("once", () => make());

function readClass() { return (() => Order.unit)(); }
function make() { return (() => new Order().total)(); }
function makeInGenerator() { return [...(function* () { yield new Order().total; })()][0]; }
function nested() { return (() => (() => new Order().total)())(); }
function returned() { return () => new Order().total; }

// The closures that suspend: what each gives when it has settled.
function suspended() {
  const settle = (promise: Promise<unknown>) => promise.then((v) => "value " + String(v), String);
  return [settle(asyncNew()), settle(asyncAfter()), settle(asyncGenerator())];
}
function asyncNew() { return (async () => { const order = new Order(); await step(); return order.total; })(); }
function asyncAfter() { return (async () => { await step(); return new Order().total; })(); }
function asyncGenerator() {
  return (async () => { for await (const n of (async function* () { yield new Order().total; })()) return n; })();
}
async function step() {}

(async () => {
  for (const result of early) console.log("early suspended", await result);
  for (const result of suspended()) console.log("late suspended", await result);
})();
