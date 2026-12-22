"use strict";
// R-LATE-SLOTS: preventExtensions / seal / freeze on a literal that has a late
// key, then the late store, in strict code: a TypeError, the key stays absent.
function attempt(tag: string, f: () => void) {
  try { f(); console.log(tag, "stored"); } catch (e: any) { console.log(tag, e instanceof TypeError, e.constructor.name); }
}
const p: any = { a: 1 };
Object.preventExtensions(p);
attempt("pe", () => { p.late = 2; });
console.log(p.a, p.late, "late" in p, Object.keys(p).join(","));
const s: any = { a: 1 };
Object.seal(s);
attempt("seal", () => { s.late = 2; });
attempt("seal-own", () => { s.a = 5; });
console.log(s.a, s.late, "late" in s, Object.keys(s).join(","));
const f: any = { a: 1 };
Object.freeze(f);
attempt("freeze", () => { f.late = 2; });
attempt("freeze-own", () => { f.a = 5; });
console.log(f.a, f.late, "late" in f, Object.keys(f).join(","));
const q: any = { a: 1 };
q.late = 2;
Object.freeze(q);
attempt("late-then-freeze", () => { q.late = 3; });
attempt("late-then-freeze-more", () => { q.more = 3; });
console.log(q.a, q.late, q.more, Object.keys(q).join(","));
const z: any = {};
Object.preventExtensions(z);
attempt("empty", () => { z.late = 1; });
console.log(z.late, Object.keys(z).length);
let t = 0, thrown = 0;
for (let i = 0; i < 200; i++) {
  const o: any = { n: i };
  if (i % 3 === 0) Object.preventExtensions(o);
  else if (i % 3 === 1) Object.seal(o);
  try { o.late = i; } catch (e) { thrown++; }
  t += (o.late === undefined ? 1 : o.late) + Object.keys(o).length;
}
console.log(t, thrown);
