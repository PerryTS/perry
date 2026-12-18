// R-LATE-SLOTS: a data definition (Object.defineProperty and its kin) under a
// key of a literal that is no birth key. A definition that meets the key
// present (a second definition, the same definition run twice on one object,
// a definition after the key's store) takes the object off its family, so a
// literal with such a definition has no late slots.
const a: any = {};
Object.defineProperty(a, "hid", { value: 1, enumerable: false, writable: true, configurable: true });
a.n = 7;
console.log(a.hid, a.n, Object.keys(a).join(","), JSON.stringify(a));
// a second definition changes the attributes of the present key
const c: any = {};
Object.defineProperty(c, "x", { value: 1, enumerable: false, writable: true, configurable: true });
Object.defineProperty(c, "x", { enumerable: true });
c.z = 4;
console.log(c.x, c.z, Object.keys(c).join(","));
// a definition after the key's store: not writable any more
const d: any = {};
d.y = 2;
Object.defineProperty(d, "y", { writable: false });
try { d.y = 3; } catch (err) { console.log("T", err instanceof TypeError); }
d.z = 4;
console.log(d.y, d.z, Object.keys(d).join(","), JSON.stringify(Object.getOwnPropertyDescriptor(d, "y")));
// the same definition run twice on one object
function def(o: any, v: number) { Object.defineProperty(o, "x", { value: v, enumerable: false, writable: true, configurable: true }); }
const e: any = {};
def(e, 1); def(e, 2);
e.z = 4;
console.log(e.x, e.z, Object.keys(e).join(","));
// default attributes, after the key's store
const f: any = {};
f.y = 2;
Object.defineProperty(f, "y", { value: 5, writable: true, enumerable: true, configurable: true });
f.z = 4;
console.log(f.y, f.z, Object.keys(f).join(","));
// all attributes false: the second definition of another value throws
function fix(o: any, v: number) { try { Object.defineProperty(o, "x", { value: v }); } catch (err: any) { console.log("T", err instanceof TypeError); } }
const g: any = {};
fix(g, 1); fix(g, 1); fix(g, 2);
try { g.x = 9; } catch (err) { console.log("T", err instanceof TypeError); }
g.z = 4;
console.log(g.x, g.z, Object.keys(g).join(","));
// Reflect.defineProperty and Object.defineProperties
const h: any = {};
h.k = 1;
console.log(Reflect.defineProperty(h, "k", { value: 2, enumerable: false }), h.k, Object.keys(h).length);
h.m = 3;
Object.defineProperties(h, { m: { value: 4, writable: false }, w: { value: 5, enumerable: true } });
try { h.m = 6; } catch (err) { console.log("T", err instanceof TypeError); }
h.late = 7;
console.log(h.k, h.m, h.w, h.late, Object.keys(h).join(","));
// one definition on the hole, then late stores
function mk(i: number): any {
  const o: any = {};
  Object.defineProperty(o, "k", { value: i, enumerable: false, configurable: true, writable: true });
  if (i & 1) o.v = i;
  o.w = "w" + i;
  if (i % 5 === 0) Object.defineProperty(o, "w", { enumerable: false });
  return o;
}
let t = 0;
for (let i = 0; i < 200; i++) { const o = mk(i); t += o.k + o.w.length + (o.v === undefined ? 1 : o.v) + Object.keys(o).length; }
console.log(t);
