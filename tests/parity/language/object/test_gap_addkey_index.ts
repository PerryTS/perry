"use strict";
function show(tag, o) {
  const ks = Object.keys(o);
  const fi = [];
  for (const k in o) fi.push(k);
  console.log(tag, ks.join(","), fi.join(","), JSON.stringify(o), Reflect.ownKeys(o).map(String).join(","));
}
function add4(o, i) { o.a = i; o.b = i + 1; o.c = i + 2; o.d = i + 3; }

function addIdx(o, i) { o.a = i; o[2] = i; o.b = i; o["0"] = i; o.c = i; o[10] = i; o.d = i; }
for (let i = 0; i < 2; i++) { const t = {}; addIdx(t, i); show("idx" + i, t); }
const t = {}; t[1] = 1; add4(t, 2); t["01"] = 3; t[4294967294] = 4; t[4294967295] = 5; show("big", t);
const s = {}; add4(s, 1); s[-1] = 1; s["1.5"] = 2; s[3] = 3; show("neg", s);
export {};
