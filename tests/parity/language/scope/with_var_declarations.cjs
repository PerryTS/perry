// A `var` declaration in a `with` body binds the name in the function and
// writes the object when it has the name.
const show = (name, f) => { let r; try { r = f(); } catch (e) { r = e.name + ": " + e.message; } console.log(name, r); };
show("var", () => { const o = { x: 0 }; with (o) { var x = 1; } return [o.x, x]; });
show("var miss", () => { const o = {}; with (o) { var x = 1; } return [o.x, x]; });
show("var bare", () => { const o = { x: 7 }; with (o) { var x; } return [o.x, x]; });
show("var keeps", () => { var x = 5; with ({}) { var x; } return x; });
show("var list", () => { const o = { a: 0, c: 0 }; with (o) { var a = 1, b = a + 1, c = b + 1, d; } return [o, a, b, c, d]; });
show("var name", () => { const o = { f: 0, C: 0 }; with (o) { var f = () => 1, C = class {}; } return [o.f.name, o.C.name, f, C]; });
show("object", () => { const o = { x: 0 }; with (o) { var { x } = { x: 4 }; } return [o.x, x]; });
show("object rename", () => { const o = { x: 0 }; with (o) { var { a: x, y } = { a: 4, y: 5 }; } return [o, x, y]; });
show("object default", () => { const o = { x: 0, z: 3 }; with (o) { var { x = z, w = x + 1 } = {}; } return [o, x, w]; });
show("object rest", () => { const o = { r: 0 }; with (o) { var { a, ...r } = { a: 1, b: 2 }; } return [o, a, r]; });
show("array", () => { const o = { x: 0, r: 0 }; with (o) { var [x, y = 9, ...r] = [1, undefined, 3, 4]; } return [o, x, y, r]; });
show("nested", () => { const o = { x: 0, y: 0 }; with (o) { var { a: [x, { b: y = 6 }], c: { z } } = { a: [1, {}], c: { z: 2 } }; } return [o, x, y, z]; });
show("nullish", () => { const o = { x: 0 }; with (o) { var { x } = null; } return o; });
show("for of", () => { const o = { x: 0 }, seen = []; with (o) { for (var x of [1, 2]) seen.push(x, o.x); } return [o.x, x, seen]; });
show("for in", () => { const o = { x: 0 }; with (o) { for (var x in { k: 1 }); } return [o.x, x]; });
show("for of array", () => { const o = { x: 0 }; with (o) { for (var [x, y = 2] of [[1]]); } return [o, x, y]; });
show("for of object", () => { const o = { x: 0 }; with (o) { for (var { x, a: { y } } of [{ x: 1, a: { y: 2 } }]); } return [o, x, y]; });
show("for in array", () => { const o = { x: 0 }; with (o) { for (var [x, y] in { pq: 1 }); } return [o, x, y]; });
show("for", () => { const o = { i: 9 }, seen = []; with (o) { for (var i = 0, n = 2; i < n; i++) seen.push(i); } return [o, i, n, seen]; });
show("for pattern", () => { const o = { i: 9 }; with (o) { for (var [i, n] = [0, 3], k; i < n; i++) k = i; } return [o, i, n, k]; });
show("for bare", () => { const o = { i: 1 }; with (o) { for (var i; i < 3; i++); } return [o, i]; });
show("unscopables", () => { const o = { x: 0, y: 0, [Symbol.unscopables]: { x: true } }; with (o) { var x = 1, [y] = [2]; for (var x of [3]); } return [o.x, o.y, x, y]; });
show("accessor", () => { const log = [], o = { get x() { log.push("get"); return 1; }, set x(v) { log.push("set " + v); } }; with (o) { var x = 2; var { x } = { x: 3 }; for (var x of [4]); } return [log, x]; });
show("two objects", () => { const a = { x: 0, y: 0 }, b = { x: 0 }; with (a) { with (b) { var x = 1, y = 2, z = 3; for (var x of [4]); } } return [a, b, x, y, z]; });
show("statements", () => { const o = { x: 0 }; with (o) { if (o) var x = 1; l: { var x = x + 1; break l; } switch (1) { case 1: var x = x + 1; } try { var x = x + 1; throw 1; } catch (e) { var x = x + 1; } finally { var x = x + 1; } do { var x = x + 1; } while (x < 9); } return [o.x, x]; });
show("let and const", () => { const o = { x: 0, y: 0 }; let seen; with (o) { let x = 1; const [y] = [2]; for (let x of [3]); for (const y in { k: 1 }); for (let x = 0; x < 1; x++); seen = [x, y]; } return [o, seen]; });
show("function in body", () => { const o = { x: 0 }; let r; with (o) { r = (() => { var x = 1; for (var x of [2]); return x; })(); function g() { var x = 5; return x; } r += g(); } return [o, r]; });
show("closure", () => { const o = { x: 0 }; let f; with (o) { var x = 1; f = () => x++; } f(); return [o.x, x]; });
show("in a loop", () => { const out = []; for (const o of [{ x: 0 }, {}, { x: 0 }]) { with (o) { var x = out.length + 1; } out.push(o.x, x); } return out; });
show("catch", () => { const o = {}; let r; with (o) { try { throw 1; } catch (e) { var e = 2; r = e; } } return [o, r, e]; });
class K { m(o) { with_(this, o); return o; } }
function with_(self, o) { with (o) { var x = self.constructor.name; } }
console.log("method", new K().m({ x: 0 }));
function* gen(o) { with (o) { var x = yield 1; for (var y of [yield 2]); var { z } = { z: yield 3 }; } return [o, x, y, z]; }
{ const it = gen({ x: 0, y: 0, z: 0 }); it.next(); it.next("a"); it.next("b"); console.log("generator", it.next("c").value); }
const top = { v: 0, w: 0, k: 0 };
with (top) { var v = 1, u = 2; var { w } = { w: 3 }; for (var k of [4]); }
console.log("top", top, v, u, w, k);
(async (o) => {
  with (o) { var x = await 1; for await (var y of [Promise.resolve(2)]); for await (var [z] of [[3]]); var { q = await 4 } = {}; }
  console.log("async", o, x, y, z, q);
})({ x: 0, y: 0, z: 0, q: 0 });
// A variable written in a `with` body has the type of the last write.
show("retype", () => {
  const out = [], o = {};
  { var a = 1; with (o) { var a = "x"; } out.push(a + 1); }
  { let a = 1; with (o) { a = "x"; } out.push(a + 1); }
  { let a = 1.5; with (o) { a += "x"; } out.push(a + 1); }
  { let a = 1; with (o) { a &&= "x"; } out.push(a + 1); }
  { let a = 1; with (o) { [a] = ["x"]; } out.push(a + 1); }
  { let a = 1; with (o) { ({ a } = { a: "x" }); } out.push(a + 1); }
  { let a = 1; with (o) { for (a of ["x"]); } out.push(a + 1); }
  { let a = 1; with (o) { for (a in { k: 1 }); } out.push(a + 1); }
  { let a = 1; with (o) { with (o) { a = "x"; } } out.push(a + 1); }
  { let a = 1; const get = () => a + 1; with (o) { a = "x"; } out.push(get()); }
  { let a = 1; const set = () => { with (o) { a = "x"; } }; set(); out.push(a + 1); }
  { let a = [1, 2]; with (o) { a = "xyz"; } out.push(a.length, a[0]); }
  { let a = true; with (o) { a = 5; } out.push(a + 1, a === true); }
  { let a = 0; for (let i = 0; i < 4; i++) { with (o) { a = i % 2 ? "s" + i : i; } } out.push(a + 1); }
  return out;
});
let outer = 1;
with ({}) { outer = "x"; }
console.log("retype outer", outer + 1);
