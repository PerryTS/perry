// A construction inside the constructor, the field initializers or a method of
// a class whose instance is scalar-replaced has its own heap `this`: its field
// definitions and `this.x` stores must land on that instance, whatever the
// field holds later.
class P {
  v = 7;
  w = 1;
  m() { return this.v + this.w; }
}
let born = 0;
class Counted { id = ++born; }
class Q { v: number; constructor(n: number) { this.v = n; } }
class QD extends Q { extra = "x"; }
class R extends P { x = this.v + 3; }
class Priv { #p = 5; q = 6; get() { return this.#p + this.q; } }
class SameKeys { f = "inner"; k = 2; }

function typed() {
  class H { f: P = new P(); }
  const h = new H();
  console.log("typed", h.f.v, h.f.w);
}
function leaks() {
  class H { f: any = new P(); }
  const h = new H();
  const z = h.f;
  console.log("leaks", z, JSON.stringify(z), Object.keys(z).length);
}
function calls() {
  class H { f: any = new P(); }
  const h = new H();
  console.log("calls", h.f.m());
  h.f = new ArrayBuffer(8);
  console.log("calls", typeof h.f.m);
}
function stores() {
  class H { f: any = new P(); }
  const h = new H();
  h.f.v = 1;
  console.log("stores", h.f.v, Object.keys(h.f).length);
  h.f = new Map();
  h.f.v = 2;
  console.log("stores", h.f.v);
}
function replaced(tag: string, make: () => any) {
  class H { f: any = new P(); }
  const h = new H();
  console.log(tag, h.f.v);
  h.f = make();
  console.log(tag, h.f.v, h.f.w);
}
function ownConstructor() {
  class H { f: any; g: any; constructor(n: number) { this.g = n; this.f = new Q(this.g + 1); } }
  const h = new H(4);
  console.log("ownConstructor", h.g, h.f.v);
}
function ownConstructorFields() {
  class H { f: any; constructor() { this.f = new P(); } }
  const h = new H();
  console.log("ownConstructorFields", h.f.v, h.f.w);
}
function inherited() {
  class H { a: any = new QD(9); b: any = new R(); }
  const h = new H();
  console.log("inherited", h.a.v, h.a.extra, h.b.v, h.b.x);
}
function sideEffects() {
  class H { f: any = new Counted(); g: any = new Counted(); }
  const h = new H();
  console.log("sideEffects", h.f.id, h.g.id, born);
}
function sameKeys() {
  // The inner class declares the outer class's own key names.
  class H { f: any = "outer"; k: any = new SameKeys(); after: any = this.f; }
  const h = new H();
  console.log("sameKeys", h.f, h.k.f, h.k.k, h.after);
}
function nestedInLiteral() {
  class H { f: any = [new P(), { p: new P() }]; }
  const h = new H();
  console.log("nestedInLiteral", h.f[0].v, h.f[1].p.w);
}
function twoLevels() {
  class Mid { p: any = new P(); n = 3; }
  class H { f: any = new Mid(); n = 4; }
  const h = new H();
  console.log("twoLevels", h.f.p.v, h.f.n, h.n);
}
function privates() {
  class H { f: any = new Priv(); }
  const h = new H();
  console.log("privates", h.f.get(), h.f.q);
}
function inMethod() {
  class H { f: any = 0; n = 2; set() { this.f = new P(); return this.n; } }
  const h = new H();
  console.log("inMethod", h.set(), h.f.v, h.f.w);
}
function inLoop() {
  let sum = 0;
  for (let i = 0; i < 1000; i++) {
    class H { f: any = new P(); }
    const h = new H();
    sum += h.f.v + h.f.w;
  }
  console.log("inLoop", sum);
}
typed();
leaks();
calls();
stores();
replaced("ArrayBuffer", () => new ArrayBuffer(8));
replaced("Uint8Array", () => new Uint8Array(8));
replaced("DataView", () => new DataView(new ArrayBuffer(8)));
replaced("Map", () => new Map());
replaced("Promise", () => Promise.resolve(1));
replaced("object", () => ({ v: "o" }));
replaced("Proxy", () => new Proxy({ v: "t" }, {}));
replaced("Array", () => [1]);
replaced("number", () => 3);
ownConstructor();
ownConstructorFields();
inherited();
sideEffects();
sameKeys();
nestedInLiteral();
twoLevels();
privates();
inMethod();
inLoop();

// Module-level binding: the original report.
class H { f: any = new P(); }
const h = new H();
console.log(h.f.v);
h.f = new ArrayBuffer(8);
console.log(h.f.v, h.f.w);
