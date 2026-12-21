// [[HasProperty]] through a proxy on the prototype chain runs only its `has`
// trap: a `false` answer is final, and the `get` trap never runs.
const log: string[] = [];
const proxy = new Proxy({}, {
  has(_t, k) { log.push("has:" + String(k)); return false; },
  get(_t, k) { log.push("get:" + String(k)); return 1; },
});
const child = Object.create(proxy);

console.log(Reflect.has(child, "y"), log.join(","));
log.length = 0;
console.log("y" in child, log.join(","));
log.length = 0;
const err = new Error("m", child);
console.log(Object.hasOwn(err, "cause"), log.join(","));

// An inherited accessor is present without running its getter.
class A {
  get g() { log.push("getter"); return undefined; }
}
log.length = 0;
console.log(Reflect.has(new A(), "g"), log.join(","));

// An inherited `undefined` value is present.
console.log(Reflect.has(Object.create({ cause: undefined }), "cause"));
const withCause = new Error("m", Object.create({ cause: undefined }));
console.log(Object.hasOwn(withCause, "cause"), withCause.cause);
