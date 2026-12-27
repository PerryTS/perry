// A class inside a function reads its superclass each time the function
// evaluates it. Before the superclass is declared, that read throws, and
// nothing after it in the class runs.
let evaluated = 0;
function key(): string { evaluated++; return "k"; }
function p(label: string, f: () => unknown): void {
  evaluated = 0;
  let out: string;
  try { out = "value " + String(f()); } catch (e) { out = String(e); }
  console.log(label, "|", out, "| evaluated", evaluated);
}

p("early declaration", () => declared());
p("early expression", () => expression());
p("early returned expression", () => new (returned())().x);
p("early expression constructed in place", () => inPlace());
p("early in place, computed name", () => inPlaceComputed());
p("early in place, after a comma", () => afterComma());
p("early computed and static members", () => members());
p("early class that names itself", () => naming());
p("early static method", () => staticMethod());
p("early two levels", () => levels());
p("early captured variable", () => captured(3));
p("early never constructed", () => unused());
p("early in a loop", () => loop());
const early = [inAsync(), inGenerator().next().value];
// A function that runs once evaluates its class once.
try { console.log(onceEarly()); } catch (e) { console.log("once early", String(e)); }
(function () {
  try { console.log(inside()); } catch (e) { console.log("once inside", String(e)); }
  function inside() { class D extends Base { static { evaluated++; } } return new D().x; }
})();

class Base {
  x = 5;
  static made = during();
  static nested() { class D extends Base { y = 1; } return new D().x; }
  static inner = Base.nested();
}
console.log("static element", Base.made, "| own body", Base.inner);
p("late declaration", () => declared());
p("late expression", () => expression());
p("late returned expression", () => new (returned())().x);
p("late expression constructed in place", () => inPlace());
p("late in place, computed name", () => inPlaceComputed());
p("late in place, after a comma", () => afterComma());
p("late computed and static members", () => members());
p("late class that names itself", () => naming());
p("late static method", () => staticMethod());
p("late two levels", () => levels());
p("late captured variable", () => captured(3));
p("late never constructed", () => unused());
p("late in a loop", () => loop());
console.log("once late", onceLate());

// Classes that extend each other: the first one reads the second too early.
try {
  // @ts-ignore
  class A extends B {}
  // @ts-ignore
  class B extends A {}
} catch (e) { console.log("cycle", String(e)); }

function declared() { class D extends Base {} return new D().x; }
function expression() { const D = class extends Base { y = 1; }; const d = new D(); return d.x + d.y; }
function returned() { return class extends Base {}; }
function inPlace() { return new (class extends Base {})().x; }
function inPlaceComputed() { return new (class extends Base { [key()]() { return 1; } })().x; }
function afterComma() { return (key(), new (class extends Base {})()).x; }
function members() {
  class D extends Base { static [key()] = key(); static { evaluated++; } }
  return new D().x;
}
function naming() { class D extends Base { copy() { return new D(); } } return new D().copy().x; }
function staticMethod() { class D extends Base { static n = 2; static make(k: number) { return new D().x + D.n + k; } } return D.make(1) + D.make(2); }
function levels() { class D extends Base {} class E extends D {} return new E().x; }
function captured(n: number) { class D extends Base { y = n; } const d = new D(); return d.x + d.y; }
function unused() { class D extends Base {} return "done"; }
function loop() { let s = 0; for (let i = 0; i < 3; i++) { class D extends Base {} s += new D().x; } return s; }
function onceEarly() { class D extends Base { static { evaluated++; } } return new D().x; }
function onceLate() { class D extends Base { static s = 2; } return new D().x + D.s; }
function during() { try { class D extends Base {} return new D().x; } catch (e) { return String(e); } }
async function inAsync() { try { class D extends Base {} return new D().x; } catch (e) { return String(e); } }
function* inGenerator() { try { class D extends Base {} yield new D().x; } catch (e) { yield String(e); } }
Promise.all(early).then(async (values) => {
  console.log("early async and generator", values.join(" | "));
  console.log("late async and generator", await inAsync(), inGenerator().next().value);
});
