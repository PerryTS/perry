class C { a: number; b: number; constructor(a: number) { this.a = a; this.b = a * 2; } sum(): number { return this.a + this.b; } }
function run(o: C): number { return o.sum(); }
let s = 0; for (let i = 0; i < 8; i++) s += run(new C(i));
const r = run(C.prototype);
console.log(s, r !== r ? "NaN" : r);
const r2 = C.prototype.sum.call(C.prototype);
console.log(r2 !== r2 ? "NaN" : r2);
