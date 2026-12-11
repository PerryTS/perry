// Regression tests for #6658 (pi wall #7): an extracted builtin method used as a callback with an
// explicit `thisArg` — `arr.forEach(set.add, set)` — must invoke the builtin with `this = thisArg`,
// exactly as node does.
const FLIPPED: any = { A: ["x", "y"], B: null };
const allExpandedTypes: any[] = [
  { types: ["A", "B"], set: new Set() },
  { types: ["B"], set: new Set() },
];
for (const { types: e4, set: t4 } of allExpandedTypes) {
  for (const r4 of e4) {
    const e5 = FLIPPED[r4];
    e5 ? e5.forEach(t4.add, t4) : t4.add(r4);
  }
}
console.log("sizes:", allExpandedTypes[0].set.size, allExpandedTypes[1].set.size);

const s = new Set<string>();
["a", "b"].forEach(s.add, s);
const t4: any = new Set();
["a"].forEach(t4.add, t4);
const add = t4.add;
add.call(t4, "q");
const rows: any[] = [{ set: new Set() }];
for (const { set: r } of rows) ["a"].forEach(r.add, r);
const e5t: any = ["z1", "z2"];
const t5: any = new Set();
e5t ? e5t.forEach(t5.add, t5) : t5.add("z");
console.log("anchors:", s.size, t4.size, rows[0].set.size, t5.size);

const SRC: any = { A: ["x", "y"] };
const KEYS = ["A"];
const dyn = SRC[KEYS[0]];
const ds: any = new Set();
dyn.forEach(ds.add, ds);
const m: any = new Map();
dyn.forEach(m.set, m);
const a2: any = [];
dyn.forEach(a2.push, a2);
console.log("dynamic:", ds.size, m.size, m.get("x"), m.get("y"), a2.length);

const marker = { tag: "T" };
const seen: boolean[] = [];
function observe(this: any): boolean {
  seen.push(this === marker);
  return true;
}
dyn.forEach(observe, marker);
dyn.map(observe, marker);
dyn.filter(observe, marker);
dyn.every(observe, marker);
dyn.some(function (this: any) { seen.push(this === marker); return false; }, marker);
dyn.find(function (this: any) { seen.push(this === marker); return false; }, marker);
dyn.findIndex(function (this: any) { seen.push(this === marker); return false; }, marker);
dyn.findLast(function (this: any) { seen.push(this === marker); return false; }, marker);
dyn.findLastIndex(function (this: any) { seen.push(this === marker); return false; }, marker);
console.log("family this-bound:", seen.length, seen.every(Boolean));
