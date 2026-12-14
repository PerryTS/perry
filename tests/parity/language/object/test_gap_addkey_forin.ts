"use strict";
function show(tag, o) {
  const ks = Object.keys(o);
  const fi = [];
  for (const k in o) fi.push(k);
  console.log(tag, ks.join(","), fi.join(","), JSON.stringify(o), Reflect.ownKeys(o).map(String).join(","));
}
function add4(o, i) { o.a = i; o.b = i + 1; o.c = i + 2; o.d = i + 3; }

const P = { z: 1, b: 2 }; Object.defineProperty(P, "h", { value: 1, enumerable: true });
function mk(i) { const o = Object.create(P); add4(o, i); return o; }
for (let i = 0; i < 2; i++) { const o = mk(i); const ks = []; for (const k in o) ks.push(k); console.log("forin" + i, ks.join(","), Object.keys(o).join(",")); }
const o2 = {}; o2.c = 1; o2.a = 2; const ks2 = []; for (const k in o2) { ks2.push(k); if (k === "c") { o2.b = 3; delete o2.a; } } console.log("mut", ks2.join(","), Object.keys(o2).join(","));
const o3 = {}; add4(o3, 1); const ks3 = []; for (const k in o3) { ks3.push(k); if (k === "a") { delete o3.c; o3.e = 1; } } console.log("mut2", ks3.join(","));
console.log(JSON.stringify(o3), JSON.stringify(o3, ["d", "a"]), JSON.stringify({ x: o2, y: o3 }));
export {};
