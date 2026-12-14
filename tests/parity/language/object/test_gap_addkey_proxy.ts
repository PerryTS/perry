"use strict";
function show(tag, o) {
  const ks = Object.keys(o);
  const fi = [];
  for (const k in o) fi.push(k);
  console.log(tag, ks.join(","), fi.join(","), JSON.stringify(o), Reflect.ownKeys(o).map(String).join(","));
}
function add4(o, i) { o.a = i; o.b = i + 1; o.c = i + 2; o.d = i + 3; }

const log = [];
const target = {};
const p = new Proxy(target, {
  set(t, k, v, r) { log.push("set:" + String(k)); return Reflect.set(t, k, v, r); },
  defineProperty(t, k, d) { log.push("def:" + String(k)); return Reflect.defineProperty(t, k, d); },
});
add4(p, 1); console.log(log.join(",")); show("target", target); show("proxy", p);
function addRev(o, i) { o.d = i; o.c = i; o.b = i; o.a = i; }
const t2 = {}; const p2 = new Proxy(t2, {}); addRev(p2, 2); show("t2", t2);
const t3 = {}; t3.c = 1; const p3 = new Proxy(t3, { ownKeys(t) { return Reflect.ownKeys(t).reverse(); } }); add4(p3, 3); show("p3", p3); show("t3", t3);
const child = Object.create(new Proxy({}, { set(t, k, v, r) { log.push("pset:" + String(k)); return Reflect.set(t, k, v, r); } }));
add4(child, 4); console.log(log.slice(-4).join(",")); show("child", child);
export {};
