"use strict";
function show(tag, o) {
  const ks = Object.keys(o);
  const fi = [];
  for (const k in o) fi.push(k);
  console.log(tag, ks.join(","), fi.join(","), JSON.stringify(o), Reflect.ownKeys(o).map(String).join(","));
}
function add4(o, i) { o.a = i; o.b = i + 1; o.c = i + 2; o.d = i + 3; }

function addRev(o, i) { o.d = i; o.c = i; o.b = i; o.a = i; }
const a = {}; add4(a, 1); const b = {}; addRev(b, 2); const c = {}; c.c = 1; c.a = 2;
show("s1", { ...a }); show("s2", { ...b }); show("s3", { ...c }); show("s4", { ...b, ...a }); show("s5", { x: 1, ...c, a: 9 });
const d = {}; add4(d, 1); delete d.b; show("s6", { ...d }); d.b = 2; show("s7", { ...d });
show("as1", Object.assign({}, b)); show("as2", Object.assign({}, c, a));
const e = Object.assign({}, c); e.b = 5; e.d = 6; show("as3", e);
const f = { ...c }; f.b = 1; add4(f, 3); show("s8", f);
console.log(JSON.stringify(Object.entries(b)), JSON.stringify(Object.values(c)), JSON.stringify(structuredClone(b)));
export {};
