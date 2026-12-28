"use strict";
// Strict code throws for each write that a frozen, sealed or non-extensible object refuses.
const fresh = Symbol("fresh");
const have = Symbol("have");
class Point { p = 1; }
const make: Record<string, () => any> = {
  object: () => ({ p: 1 }),
  array: () => [1, 2],
  function: () => function f() {},
  arrow: () => () => 1,
  instance: () => new Point(),
  class: () => class { static p = 1; },
  map: () => new Map(),
  set: () => new Set(),
  error: () => new Error("e"),
  date: () => new Date(0),
  regexp: () => /x/,
  promise: () => Promise.resolve(),
  typed: () => new Uint16Array(0),
  bytes: () => new Uint8Array(0),
  bare: () => Object.create(null),
};
const attempt = (f: () => unknown) => {
  try {
    f();
    return "ok";
  } catch (e: any) {
    return e.constructor.name + ": " + e.message;
  }
};
for (const kind in make) {
  for (const level of ["freeze", "seal", "preventExtensions"] as const) {
    const o = make[kind]();
    o[have] = 1;
    if (level === "freeze" && ArrayBuffer.isView(o)) continue;
    Object[level](o);
    const key: any = "dy" + kind;
    console.log(kind, level);
    console.log(" symbol", attempt(() => { o[fresh] = 1; }));
    console.log(" name", attempt(() => { o.fresh = 1; }));
    console.log(" computed", attempt(() => { o[key] = 1; }));
    console.log(" define", attempt(() => Object.defineProperty(o, "d", { value: 1 })));
    console.log(" define symbol", attempt(() => Object.defineProperty(o, fresh, { value: 1 })));
    console.log(" reflect", Reflect.set(o, fresh, 1), Reflect.set(o, "fresh", 1), Reflect.defineProperty(o, fresh, { value: 1 }));
    console.log(" absent", fresh in o, "fresh" in o, key in o, "d" in o);
  }
}
const frozen: any = Object.freeze({ [have]: 1, a: 1 });
console.log(attempt(() => { frozen[have] = 2; }), frozen[have]);
console.log(attempt(() => { frozen.a = 2; }), frozen.a);
class Declared { static s = 1; }
(Declared as any)[have] = 1;
Object.freeze(Declared);
try { (Declared as any)[have] = 2; } catch (e: any) { console.log(e.constructor.name); }
console.log((Declared as any)[have]);
console.log(attempt(() => Object.defineProperty(Declared, "d", { value: 1 })), attempt(() => { (Declared as any).e = 1; }));
// A Proxy refuses by its target or by its trap.
const store = (o: any, key: any) => {
  try {
    o[key] = 1;
    return "silent";
  } catch (e: any) {
    return e.constructor.name;
  }
};
for (const level of ["freeze", "seal", "preventExtensions"] as const) {
  const locked: any = Object[level](new Proxy({}, {}));
  console.log(level, store(locked, fresh), store(locked, "n"), store(locked, 3), fresh in locked);
}
const refusing = new Proxy({}, { set: () => false });
console.log(store(refusing, fresh), store(refusing, "n"), store(refusing, 3), store(new Proxy({}, {}), fresh));
