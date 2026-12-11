"use strict";
function show(tag, o) {
  const ks = Object.keys(o);
  const fi = [];
  for (const k in o) fi.push(k);
  console.log(tag, ks.join(","), fi.join(","), JSON.stringify(o), Reflect.ownKeys(o).map(String).join(","));
}
function add4(o, i) { o.a = i; o.b = i + 1; o.c = i + 2; o.d = i + 3; }

function addRev(o, i) { o.d = i; o.c = i; o.b = i; o.a = i; }
function addMid(o, i) { o.c = i; o.a = i; o.d = i; o.b = i; }
for (let i = 0; i < 3; i++) { const t = {}; add4(t, i); show("in" + i, t); }
for (let i = 0; i < 3; i++) { const t = {}; addRev(t, i); show("rev" + i, t); }
for (let i = 0; i < 3; i++) { const t = {}; addMid(t, i); show("mid" + i, t); }
const mixed = [];
for (let i = 0; i < 6; i++) { const t = {}; if (i % 3 === 0) add4(t, i); else if (i % 3 === 1) addRev(t, i); else addMid(t, i); mixed.push(t); }
mixed.forEach((t, i) => show("mix" + i, t));
const p = {}; p.c = 1; show("partial1", p); p.a = 2; show("partial2", p); add4(p, 9); show("partial3", p);
const q = {}; q.b = 1; q.d = 2; q.a = 3; q.c = 4; show("skip", q);
const r = {}; add4(r, 1); r.e = 5; r.a = 7; show("extra", r);
export {};
