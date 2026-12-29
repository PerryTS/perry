class C { _v = 3; get v(): number { return this._v * 10; } set v(n: number) { this._v = n; } }
function g(o: C): number { return o.v; }
function st(o: C, n: number): void { o.v = n; }
let s = 0; for (let i = 0; i < 10; i++) { const c = new C(); st(c, i); s += g(c); }
const p: any = C.prototype;
console.log(s, g(p));
st(p, 6);
console.log(g(p), Object.getOwnPropertyNames(p).join(","), typeof p.constructor);
