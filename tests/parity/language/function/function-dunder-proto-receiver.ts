// A function reads `__proto__` through %Object.prototype%'s accessor with itself as `this`:
// the answer is its own [[Prototype]], %Function.prototype% by default.
const ar: any = () => 1;
function f() {}
const fe: any = function () {};
class C {}
async function af() {}
function* g() {}
const bf: any = f.bind(null);
const m: any = { m() {} }.m;
for (const [n, x] of [["arrow", ar], ["decl", f], ["expr", fe], ["class", C], ["async", af], ["gen", g], ["bound", bf], ["method", m]] as Array<[string, any]>) {
  const p = x.__proto__;
  console.log(n, typeof p, p === Object.getPrototypeOf(x), p === Function.prototype);
}
const r: any = () => 2; Object.setPrototypeOf(r, null); console.log("arrow null", r.__proto__);
const r2: any = () => 2; const o = { t: 1 }; Object.setPrototypeOf(r2, o); console.log("arrow obj", r2.__proto__ === o);
const r3: any = () => 3; r3.__proto__ = o; console.log("arrow set", Object.getPrototypeOf(r3) === o, r3.t);
console.log("in", "__proto__" in ar, Object.hasOwn(ar, "__proto__"));
