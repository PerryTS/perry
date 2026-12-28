// A write inside `with` to a name nothing declares creates a property of the global object.
with ({}) { zz = 1; }
console.log(typeof zz, globalThis.zz, "zz" in globalThis);
with ({ q: 1 }) { q = 2; yy = q; yy += 1; yy++; }
console.log(yy, globalThis.yy, typeof q, delete globalThis.yy, typeof yy);
with ({}) { (function () { inner = 5; })(); }
console.log(inner, globalThis.inner);
function f(o) { with (o) { p5 = "x5"; own = 7; } return o.own; }
console.log(f({ own: 1 }), p5, globalThis.p5, typeof own);
globalThis.pre = 1;
with ({}) { pre = 2; with ({}) { pre += 1; deep = pre; } }
console.log(globalThis.pre, pre, deep, globalThis.deep);
var o = { foo: 1 };
with (o) { foo = 42; }
try { foo; } catch (e) { console.log(e.name, o.foo); }
with ({}) { [d1, { d2 }] = [1, { d2: 2 }]; fn = () => 4; }
console.log(globalThis.d1, d2, globalThis.d2, fn(), globalThis.fn.name);
var v = 1; with ({}) { v = 2; } console.log(v);
