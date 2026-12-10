"use strict";
function show(tag, o) {
  const ks = Object.keys(o);
  const fi = [];
  for (const k in o) fi.push(k);
  console.log(tag, ks.join(","), fi.join(","), JSON.stringify(o), Reflect.ownKeys(o).map(String).join(","));
}
function add4(o, i) { o.a = i; o.b = i + 1; o.c = i + 2; o.d = i + 3; }

const s1 = Symbol("s1"), s2 = Symbol("s2");
function addSym(o, i) { o[s2] = i; o.a = i; o[s1] = i; o.b = i; }
for (let i = 0; i < 2; i++) {
  const t = {}; addSym(t, i); add4(t, i);
  show("sym" + i, t);
  console.log(Object.getOwnPropertySymbols(t).map(String).join(","), t[s1], t[s2]);
}
const u = {}; u[s1] = 1; u.c = 2; u[s2] = 3; u.a = 4; delete u[s1]; u[s1] = 5; show("u", u);
console.log(Object.getOwnPropertySymbols(u).map(String).join(","));
const v = { ...u }; show("spread", v); console.log(Object.getOwnPropertySymbols(v).map(String).join(","));
export {};
