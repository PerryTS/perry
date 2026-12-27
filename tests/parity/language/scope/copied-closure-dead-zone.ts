// The compiler copies a small function into its callers, and a closure in it
// with it. The closure reads a binding that is declared later: each copy that
// runs before the declaration throws.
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
