// The [[Prototype]] of a NativeError instance is that NativeError's prototype, whose [[Prototype]] is
// %Error.prototype% (ECMA-262 20.5.6.1.1, 20.5.6.2, 20.5.7.2): two steps reach its `name` and `message`.
const ep: any = Object.getPrototypeOf(Object.getPrototypeOf(new TypeError("x"))); const n = ep.name; console.log(n || "falsy", n ? "T" : "F", n === undefined, typeof n);
function part1() {
  const e: any = new TypeError("x"); const tp: any = Object.getPrototypeOf(e); console.log(tp === TypeError.prototype, tp === Error.prototype, tp.constructor === TypeError, Object.hasOwn(tp, "toString"), tp.name);
}
part1();
function part2() {
  const e: any = new AggregateError([], "x"); const p2: any = Object.getPrototypeOf(Object.getPrototypeOf(e)); const s: any = new SyntaxError("x"); const q: any = Object.getPrototypeOf(s); console.log(p2.name || "falsy", q.name, q === SyntaxError.prototype);
}
part2();
function part3() {
  const tp: any = Object.getPrototypeOf(new TypeError("x")); const ep: any = Object.getPrototypeOf(tp); console.log(ep === Error.prototype, ep === Object.prototype, typeof ep.toString, Object.hasOwn(ep, "message"));
}
part3();
function part4() {
  class X extends TypeError {} const p1: any = Object.getPrototypeOf(new X("x")); const p2: any = Object.getPrototypeOf(p1); const p3: any = Object.getPrototypeOf(p2); console.log(p1 === X.prototype, p2 === TypeError.prototype, p3 === Error.prototype, p3.name || "falsy");
}
part4();
function part5() {
  let caught: any;
  try { (null as any).x; } catch (e) { caught = e; }
  const ep: any = Object.getPrototypeOf(Object.getPrototypeOf(caught));
  const n = ep.name; console.log(n, typeof n, n || "falsy", ep === Error.prototype);
}
part5();
function part6() {
  const ep: any = Object.getPrototypeOf(TypeError.prototype); const n = ep.name; console.log(n, ep.message === "", typeof ep.toString);
}
part6();
function part7() {
  const ep: any = Error.prototype; const n = ep.name; const tp: any = TypeError.prototype; console.log(n, tp.name, Object.getPrototypeOf(tp) === ep);
}
part7();
function part8() {
  const e: any = new TypeError("x"); const ep: any = Object.getPrototypeOf(Object.getPrototypeOf(e)); const n = ep.name; console.log(n, typeof ep.message);
}
part8();
function part9() {
  let caught: any;
  try { (null as any).x; } catch (e) { caught = e; }
  const ep: any = Object.getPrototypeOf(Object.getPrototypeOf(caught));
  if (ep.name === undefined) console.log("undef"); else console.log("def");
  if (typeof ep.name === "string") console.log("str"); else console.log("not str");
  const s: string = ep.name; console.log(s + "!", s.length, `${ep.name}`, ep.name ?? "dflt", ep.name || "or");
  function nm(p: any): string { return p.name; } console.log(nm(ep) + "?", nm(ep).length);
}
part9();
