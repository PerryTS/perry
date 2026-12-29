// A class constructor has the own data property `prototype` (ECMA-262 15.7.14): the descriptor map of a
// class holds that prototype object under `prototype`, however the map is read.
class K { m(): number { return 1; } }
const d: any = Object.getOwnPropertyDescriptors(K);
const v = d.prototype.value;
if (typeof v === "object") console.log("obj"); else console.log("not obj");
if (typeof v === "number") console.log("num"); else if (typeof v === "string") console.log("str"); else if (typeof v === "undefined") console.log("undef"); else console.log("other");
const o: object = d.prototype.value; console.log(Object.keys(Object.getOwnPropertyDescriptors(o)).join(","), (o as any).m());
function pv(c: any): any { return Object.getOwnPropertyDescriptors(c).prototype.value; } console.log(typeof pv(K), pv(K) === K.prototype, new K() instanceof (pv(K).constructor));
function part1() {
  class K {} const d: any = Object.getOwnPropertyDescriptors(K); const k = "prototype"; const v = d[k].value; console.log(typeof v);
}
part1();
function part2() {
  class K {} const e: any = Object.getOwnPropertyDescriptors(K).prototype; console.log(typeof e, typeof e.value, e.writable);
}
part2();
function part3() {
  class K {} const d: any = Object.getOwnPropertyDescriptors(K); for (const k of Object.keys(d).sort()) console.log(k, typeof d[k].value);
}
part3();
function part4() {
  class K {} const d: any = Object.getOwnPropertyDescriptors(K); const T: any = function () {}; Object.defineProperties(T, { prototype: d.prototype }); console.log(T.prototype === K.prototype);
}
part4();
function part5() {
  class K { m() { return 1; } } const d: any = Object.getOwnPropertyDescriptors(K); console.log(typeof d.name.value, typeof d.length.value, typeof d.prototype.writable);
}
part5();
function part6() {
  class K { static s = { a: 1 }; } const d: any = Object.getOwnPropertyDescriptors(K); const v = d.s.value; console.log(typeof v);
}
part6();
function part7() {
  function F() {} const d: any = Object.getOwnPropertyDescriptors(F); const v = d.prototype.value; console.log(typeof v);
}
part7();
function part8() {
  const d: any = Object.getOwnPropertyDescriptors(Map); const v = d.prototype.value; console.log(typeof v);
}
part8();
