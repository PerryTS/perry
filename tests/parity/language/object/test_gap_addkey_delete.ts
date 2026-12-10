"use strict";
function show(tag, o) {
  const ks = Object.keys(o);
  const fi = [];
  for (const k in o) fi.push(k);
  console.log(tag, ks.join(","), fi.join(","), JSON.stringify(o), Reflect.ownKeys(o).map(String).join(","));
}
function add4(o, i) { o.a = i; o.b = i + 1; o.c = i + 2; o.d = i + 3; }

for (const k of ["a", "b", "c", "d"]) {
  const t = {}; add4(t, 1); delete t[k]; show("del-" + k, t); t[k] = 9; show("readd-" + k, t);
}
const u = {}; u.a = 1; u.b = 2; delete u.a; u.c = 3; u.a = 4; show("u", u); add4(u, 5); show("u2", u);
const w = {}; add4(w, 1); delete w.b; delete w.c; w.c = 1; w.b = 2; show("w", w);
const x = {}; x.a = 1; delete x.a; show("x0", x); x.a = 2; x.b = 3; show("x1", x);
for (let i = 0; i < 3; i++) { const t = {}; add4(t, i); delete t.b; add4(t, i + 10); show("again" + i, t); }
export {};
