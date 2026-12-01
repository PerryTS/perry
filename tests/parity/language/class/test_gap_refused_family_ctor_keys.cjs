"use strict";
// A class refused as a layout family is born keyless: its constructor
// stores of `this` add the keys. react-dom describeNativeComponentFrame
// (`var Fake = function () {}; Reflect.construct(fn, [], Fake)`) keeps
// every class a family; a newTarget the program cannot name refuses them.
class P {
  constructor(a) { this.a = a; this.b = 2; }
  sum() { return this.a + this.b; }
}
class Cache {
  constructor(max) {
    this.cache = new Map();
    this.totalSize = 0;
    this.maxSize = max;
  }
  set(k, v) { this.cache.set(k, v); this.totalSize += 1; }
  get(k) { return this.cache.get(k); }
}
class Init {
  constructor(v) { this.init(v); this.z = v + 2; }
  init(v) { this.x = v; this.y = v + 1; }
  total() { return this.x + this.y + this.z; }
}
function probe(fn) {
  var Fake = function () {};
  return Reflect.construct(fn, [], Fake) instanceof Fake;
}
function describe(fn) {
  var Fake = function () { throw Error(); };
  Object.defineProperty(Fake.prototype, "props", { set: function () { throw Error(); } });
  try { Reflect.construct(fn, [], Fake); } catch (x) { return x instanceof Error; }
  return false;
}
function unnamed(fn, nt) { return Object.getPrototypeOf(Reflect.construct(fn, [], nt)) === nt.prototype; }
const p = new P(1);
console.log(Object.keys(p).join(), p.a, p.b, p.sum(), probe(function G() {}), P.name);
const c = new Cache(4);
console.log(c.totalSize, c.maxSize, Object.keys(c).join());
c.set("a", 1);
console.log(c.totalSize, c.get("a"), describe(function F() {}));
console.log(unnamed(P, Cache), unnamed(function H() {}, P));
const r = new Init(1);
console.log(Object.keys(r).join(), r.total(), unnamed(Init, Init));
const q = new P(5);
q.c = 3;
console.log(Object.keys(q).join(), q.sum(), JSON.stringify(new Cache(1)));
