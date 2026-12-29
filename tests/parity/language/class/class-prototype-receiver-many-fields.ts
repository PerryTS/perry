class C { a = 1; b = 2; c = 3; d = 4; e = 5; f = 6; g = 7; h = 8; sum(): number { return this.a + this.b + this.c + this.d + this.e + this.f + this.g + this.h; } m1(): void {} }
function run(o: C): number { return o.sum(); }
let s = 0; for (let i = 0; i < 10; i++) s += run(new C());
const p: any = C.prototype;
const r = run(p);
console.log(s, r !== r ? "NaN" : r);
