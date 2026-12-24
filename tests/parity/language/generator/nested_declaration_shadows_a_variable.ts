// @ts-nocheck
// A nested generator declaration is a binding of its own function. It leaves a
// variable of its name in an enclosing function alone, and calls itself by it.
let d = "module";
function a() { function* d(n) { yield n; if (n) yield* d(n - 1); } return [...d(2)].join(); }
console.log(a(), d);

function b(d) {
  const inner = (() => { function* d(n) { yield n; if (n) yield* d(n - 1); } return [...d(2)].join(); })();
  return `${inner}|${d}`;
}
console.log(b("parameter"));

function c() {
  function d() { return "function"; }
  const inner = (() => { function* d() { yield "generator"; } return [...d()].join(); })();
  return `${inner}|${d()}`;
}
console.log(c());

function e() {
  const d = () => ["arrow"];
  const make = () => { function* d() { yield "generator"; } return d; };
  return [...make()(), ...d()].join();
}
console.log(e(), d);

// In one function a declaration is the parameter or `var` of its name.
function f(d) { function* d(n) { yield n; if (n) yield* d(n - 1); } return [...d(2)].join(); }
console.log(f("parameter"));
function g() { var d; function* d(n) { yield n; if (n) yield* d(n - 1); } return [...d(2)].join(); }
console.log(g());
function h(d) {
  { function* d(n) { yield n; if (n) yield* d(n - 1); } console.log([...d(2)].join()); }
  return d;
}
console.log(h("parameter"));
function i() { const o = []; for (const d of [1, 2]) { const m = () => { function* d() { yield 5; } return d().next().value; }; o.push(m() + d); } return o.join(); }
console.log(i(), d);

// It still calls itself after the block's function has returned.
function k() { { function* m(n) { yield n; if (n) yield* m(n - 1); } return m; } }
const [first, second] = [k(), k()];
console.log([...first(2)].join(), [...second(1)].join());
{ function* m(n) { yield n; if (n) yield* m(n - 1); } globalThis.kept = m; }
console.log([...globalThis.kept(2)].join());

async function j() { async function* d(n) { yield n; if (n > 1) yield* d(n - 1); } const o = []; for await (const v of d(2)) o.push(v); return o.join(); }
j().then((v) => console.log(v, d));
