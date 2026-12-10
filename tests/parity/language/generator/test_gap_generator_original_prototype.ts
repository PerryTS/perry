// A generator function's `prototype`, the original prototype its instances
// take, and a later `prototype` write (FLOOR5B arm (d)).
function* g() { yield 1; }
const i1 = g();
const p0 = g.prototype;
console.log(g.prototype === p0, Object.getPrototypeOf(i1) === p0, g.hasOwnProperty("prototype"), "prototype" in g);
console.log(Object.getPrototypeOf(p0) === Object.getPrototypeOf(g.prototype), g.hasOwnProperty("name"), g.hasOwnProperty("length"), g.hasOwnProperty("zz"));
(g as any).prototype = { x: 1 };
const i2 = g();
console.log(Object.getPrototypeOf(i1) === p0, Object.getPrototypeOf(i2).x === 1, (g.prototype as any).x === 1, g.prototype === p0);
console.log(i1.next().value, i2.next === undefined ? "no next" : "next");
async function* ag() { yield 1; }
const j1 = ag();
const q0 = ag.prototype;
console.log(ag.prototype === q0, Object.getPrototypeOf(j1) === q0, ag.hasOwnProperty("prototype"));
(ag as any).prototype = { y: 2 };
const j2 = ag();
console.log(Object.getPrototypeOf(j1) === q0, Object.getPrototypeOf(j2).y === 2, (ag.prototype as any).y, ag.prototype === q0);
// prototype not read before the write: instances born before and after.
function* h() { yield 2; }
const k1 = h();
(h as any).prototype = { w: 3 };
const k2 = h();
console.log(Object.getPrototypeOf(k1) === Object.getPrototypeOf(k2), Object.getPrototypeOf(k2).w, typeof Object.getPrototypeOf(k1).next);
// Written before any read, then read, then written again; and written after
// the first read, then written again.
function* h2() { yield 3; }
const u1 = h2();
(h2 as any).prototype = { a: 1 };
const u2 = h2();
const pa = h2.prototype;
(h2 as any).prototype = { b: 2 };
const u3 = h2();
console.log(Object.getPrototypeOf(u2) === pa, (Object.getPrototypeOf(u3) as any).b, Object.getPrototypeOf(u1) === Object.getPrototypeOf(u3), typeof Object.getPrototypeOf(u1).next, h2.hasOwnProperty("prototype"));
function* h3() {}
const v0 = h3.prototype;
const v1 = h3();
(h3 as any).prototype = { c: 1 };
const v2 = h3();
(h3 as any).prototype = { c: 2 };
const v3 = h3();
console.log(Object.getPrototypeOf(v1) === v0, (Object.getPrototypeOf(v2) as any).c, (Object.getPrototypeOf(v3) as any).c, (h3.prototype as any).c);
async function* ah() {}
const w1 = ah();
(ah as any).prototype = { d: 4 };
const w2 = ah();
console.log((Object.getPrototypeOf(w2) as any).d, Object.getPrototypeOf(w1) === Object.getPrototypeOf(w2), typeof Object.getPrototypeOf(w1).next);
// A write of a non-object: instances take %GeneratorPrototype%.
function* n() {}
const n0 = n.prototype;
(n as any).prototype = 5;
const n1 = n();
console.log(Object.getPrototypeOf(n1) === Object.getPrototypeOf(n0), (n as any).prototype);
// Reads in a loop over several generators, before and after reads/writes.
function* g2() {}
function* g3() {}
const gs: any[] = [g2, g3, g, ag, h, h2, h3, ah];
for (let r = 0; r < 3; r++) {
  let s = "";
  for (let i = 0; i < gs.length; i++) {
    const f = gs[i];
    s += ("prototype" in f ? 1 : 0) + "" + (f.hasOwnProperty("prototype") ? 1 : 0) + (f.hasOwnProperty("name") ? 1 : 0) + typeof f.prototype + (Object.getPrototypeOf(f()) === f.prototype ? "=" : "!") + "|";
  }
  console.log("gs", s);
}
const descr = Object.getOwnPropertyDescriptor(g2, "prototype")!;
console.log(descr.writable, descr.enumerable, descr.configurable, Object.getOwnPropertyNames(g2).join(","));
