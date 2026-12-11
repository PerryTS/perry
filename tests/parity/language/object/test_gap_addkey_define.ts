"use strict";
function show(tag, o) {
  const ks = Object.keys(o);
  const fi = [];
  for (const k in o) fi.push(k);
  console.log(tag, ks.join(","), fi.join(","), JSON.stringify(o), Reflect.ownKeys(o).map(String).join(","));
}
function add4(o, i) { o.a = i; o.b = i + 1; o.c = i + 2; o.d = i + 3; }

function d(o, k, attrs) { Object.defineProperty(o, k, attrs); }
const t = {}; t.a = 1; d(t, "b", { value: 2, enumerable: false, writable: true, configurable: true }); t.c = 3; t.d = 4;
show("ne", t); console.log(Object.getOwnPropertyNames(t).join(","));
const u = {}; d(u, "a", { value: 1, writable: false, enumerable: true, configurable: false }); add4Safe(u);
function add4Safe(o) { for (const k of ["a", "b", "c", "d"]) { try { o[k] = 7; } catch (e) { console.log("throw", k, e instanceof TypeError); } } }
show("ro", u); console.log(JSON.stringify(Object.getOwnPropertyDescriptor(u, "a")));
const w = {}; w.c = 1; d(w, "a", { get() { return 42; }, enumerable: true, configurable: true }); add4Safe(w); show("acc", w);
const x = {}; add4(x, 1); d(x, "b", { enumerable: false }); delete x.c; x.c = 5; show("redef", x);
console.log(Object.getOwnPropertyNames(x).join(","));
const y = {}; d(y, "c", { value: 1, writable: true, enumerable: true, configurable: true }); add4(y, 2); show("defined-first", y);
export {};
