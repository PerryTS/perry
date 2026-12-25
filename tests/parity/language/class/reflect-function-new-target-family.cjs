"use strict";
// A function-valued newTarget (react-dom describeNativeComponentFrame)
// refuses no class: the classes stay families and keep their keys.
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
const p = new P(1);
console.log(Object.keys(p).join(), p.a, p.b, p.sum(), probe(function G() {}), P.name);
const c = new Cache(4);
console.log(c.totalSize, c.maxSize, Object.keys(c).join());
c.set("a", 1);
console.log(c.totalSize, c.get("a"), describe(function F() {}));
const q = new P(5);
q.c = 3;
console.log(Object.keys(q).join(), q.sum(), JSON.stringify(new Cache(1)));
