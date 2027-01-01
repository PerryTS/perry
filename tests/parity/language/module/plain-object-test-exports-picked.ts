// The exports of a CommonJS module pass the test for a plain object: the
// value read past it is theirs, not the other object's.
import d from "./fixtures/plain_object_exports/picked.cjs";
class Cell { witness = 1; }
const o: any = { k: (s: any) => new Cell(), n: 41 };
function pick(v: any): any { if (Object.getPrototypeOf(v) === Object.prototype) return v; return o; }
const r: any = pick(process.argv.length > 5 ? o : d);
console.log(r.k("abc").witness, r.n + 1, r.n * 2);
let s: any = 0;
for (let i = 0; i < 3; i++) s += r.n;
console.log(s);
