// R-CLASS-KEYS-IMAGE: object literals whose key list is a link-time image
// constant keep Node's key order, descriptors and identity of key lists
// across literals with the same keys (different value kinds), after a
// delete and re-add, and for literals and classes made in a loop.
const a = { x: 1, y: "s", z: [1] };
const b = { x: "t", y: 2, z: null };
console.log(Object.keys(a).join(","), Object.keys(b).join(","));
console.log(JSON.stringify(Object.getOwnPropertyDescriptor(a, "y")));
const c: any = { p: 1, q: 2, r: 3 };
delete c.q;
c.q = 9;
console.log(Object.keys(c).join(","), JSON.stringify(c));
const d: any = { x: 1, y: 2 };
d.w = 3;
console.log(Object.keys(d).join(","), Object.getOwnPropertyNames(d).join(","));
class Point { x = 1; y = 2; }
const pts: any[] = [];
const lits: any[] = [];
for (let i = 0; i < 5; i++) {
  pts.push(new Point());
  lits.push({ k: i, v: "v" + i, w: i % 2 === 0 });
  const Local = class { m = i; n = i * 2; };
  pts.push(new Local());
}
console.log(pts.map((p) => Object.keys(p).join("")).join("|"));
console.log(lits.map((l) => Object.keys(l).join("") + l.v).join("|"));
const e = { k: 0, v: "x", w: false };
console.log(JSON.stringify(e), Object.entries(e).length, "k" in e, Object.hasOwn(e, "w"));
