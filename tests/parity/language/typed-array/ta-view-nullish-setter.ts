"use strict";
// R-TA-SITE-NULLISH-VIEW stores where named typed-array stores run inherited
// setters: on a `subarray` view an index key stores the element, a named key
// reaches the inherited setter. On `undefined` / `null` the key and the value
// are evaluated in node's order, then the TypeError; no setter runs.
const log: string[] = [];
// Builtin prototypes are read-only in a compiled program: the setters live on
// a prototype of the program's own, between the view and Uint8Array.prototype.
const parent = Object.create(Uint8Array.prototype, {
  watched: {
    set(this: any, x: any) {
      log.push("watched=" + x);
    },
  },
  named: {
    set(this: any, x: any) {
      log.push("named=" + x);
    },
  },
});
function k(x: any): any {
  log.push("k");
  return x;
}
function v(x: any): any {
  log.push("v");
  return x;
}
function store(d: Uint8Array, key: any, x: any): void {
  (d as any)[k(key)] = v(x);
}
function storeIdx(d: Uint8Array, i: number, x: number): void {
  d[k(i)] = v(x);
}
function addIdx(d: Uint8Array, i: number, x: number): void {
  d[k(i)] += v(x);
}
const keyObj = {
  toString() {
    log.push("toString");
    return "watched";
  },
};
const owner = new Uint8Array(8);
const relinked = Object.setPrototypeOf(new Uint8Array(8).subarray(1, 5), parent);
const view = owner.subarray(2, 6);
for (const [name, d, rd] of [["view", view, relinked], ["undefined", undefined, undefined], ["null", null, null]] as [string, any, any][]) {
  for (const key of [1, "1", "watched", "named", "-0", "1.5", keyObj]) {
    log.length = 0;
    let r = "ok";
    try {
      store(rd, key, 7);
    } catch (e: any) {
      r = e.constructor.name;
    }
    console.log(name, String(key), r, log.join(","));
  }
  for (const f of [storeIdx, addIdx]) {
    log.length = 0;
    let r = "ok";
    try {
      f(d, 3, 9);
    } catch (e: any) {
      r = e.constructor.name;
    }
    console.log(name, f.name, r, log.join(","));
  }
}
console.log(owner.join(), Array.from(relinked).join(), Object.keys(relinked).length);
