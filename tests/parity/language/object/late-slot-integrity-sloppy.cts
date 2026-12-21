// R-LATE-SLOTS: preventExtensions / seal / freeze on a literal that has a late
// key, then the late store, in sloppy code (a CommonJS module): the store is
// ignored and the key stays absent.
const p: any = { a: 1 };
Object.preventExtensions(p);
p.late = 2;
console.log(p.a, p.late, "late" in p, Object.keys(p).join(","));
const s: any = { a: 1 };
Object.seal(s);
s.late = 2; s.a = 5;
console.log(s.a, s.late, "late" in s, Object.keys(s).join(","), Object.isSealed(s));
const f: any = { a: 1 };
Object.freeze(f);
f.late = 2; f.a = 5;
console.log(f.a, f.late, "late" in f, Object.keys(f).join(","), Object.isFrozen(f));
// the late key stored first, then the object is frozen
const q: any = { a: 1 };
q.late = 2;
Object.freeze(q);
q.late = 3; q.more = 4;
console.log(q.a, q.late, q.more, Object.keys(q).join(","));
// an empty literal: every key is a late key
const z: any = {};
Object.preventExtensions(z);
z.late = 1;
console.log(z.late, Object.keys(z).length);
let t = 0;
for (let i = 0; i < 200; i++) {
  const o: any = { n: i };
  if (i % 3 === 0) Object.preventExtensions(o);
  else if (i % 3 === 1) Object.seal(o);
  o.late = i;
  t += (o.late === undefined ? 1 : o.late) + Object.keys(o).length;
}
console.log(t);
