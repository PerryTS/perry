// A Symbol key reaches a proxy on the prototype chain through its `has` trap
// only; the `get` trap never runs for a presence check.
const log: string[] = [];
const sym = Symbol("s");
const proxy = new Proxy({}, {
  has(_t, k) { log.push("has:" + String(k)); return false; },
  get(_t, k) { log.push("get:" + String(k)); return 1; },
});
const child = Object.create(proxy);

console.log(Reflect.has(child, sym), log.join(","));
log.length = 0;
console.log(sym in child, log.join(","));
log.length = 0;
console.log(Reflect.has(Object.create(child), sym), log.join(","));

// Inherited symbol data and accessors are present without being read.
const base = {
  [sym]: undefined,
  get [Symbol.toStringTag]() { log.push("getter"); return "T"; },
};
log.length = 0;
const obj = Object.create(base);
console.log(Reflect.has(obj, sym), Reflect.has(obj, Symbol.toStringTag), log.join(","));
console.log(Reflect.has(obj, Symbol("other")), Reflect.has([], Symbol.iterator));
