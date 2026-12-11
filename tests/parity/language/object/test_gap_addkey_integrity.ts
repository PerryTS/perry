"use strict";
function show(tag, o) {
  const ks = Object.keys(o);
  const fi = [];
  for (const k in o) fi.push(k);
  console.log(tag, ks.join(","), fi.join(","), JSON.stringify(o), Reflect.ownKeys(o).map(String).join(","));
}
function add4(o, i) { o.a = i; o.b = i + 1; o.c = i + 2; o.d = i + 3; }

function tryAdd(o, tag) { for (const k of ["a", "b", "c", "d"]) { try { o[k] = 5; } catch (e) { console.log(tag, "throw", k, e instanceof TypeError); } } show(tag, o); }
const f = {}; f.b = 1; Object.freeze(f); tryAdd(f, "frozen"); console.log(Object.isFrozen(f));
const s = {}; s.c = 1; Object.seal(s); tryAdd(s, "sealed"); console.log(Object.isSealed(s));
const n = {}; n.a = 1; Object.preventExtensions(n); tryAdd(n, "noext");
const e = {}; Object.freeze(e); tryAdd(e, "frozen-empty");
for (let i = 0; i < 2; i++) { const t = {}; t.a = i; if (i) Object.seal(t); tryAdd(t, "loop" + i); }
export {};
