// ARGREAD1 witness (R-ARGS-REP): `rd`, `num` and `walk` receive only arguments objects, so their
// `a.length` and `a[i]` reads take the arm the birth word guards. Every change below either keeps
// the birth word with a changed value (a length store, a mapped parameter store) or leaves it
// (a getter, a delete, an added key, a prototype edit); each read must still see the changed object.
function show(v: any): string {
  return typeof v === "string" ? JSON.stringify(v) : String(v);
}
function rd(a: any): string {
  return [a.length, a[0], a[1], a[2], a[5], a[1.5], a[-1], a[NaN], a[4294967295]].map(show).join("|");
}
function num(a: any): string {
  return [a[0] * 2, a[1] - 1, a[2] | 0].map(show).join("|");
}
function walk(a: any): string {
  let s = "";
  for (let j = 0; j < a.length; j++) s += show(a[j]) + ",";
  return s;
}
function all(a: any): string {
  return rd(a) + " ; " + num(a) + " ; " + walk(a);
}
function base(x: any, y: any) { return all(arguments); }
function one(x: any) { return all(arguments); }
function none() { return all(arguments); }
function many(x: any, y: any) { return all(arguments); }
// SB1: the getter and the delete leave the birth word.
function getter(x: any, y: any) {
  Object.defineProperty(arguments, "1", { get() { return 40; } });
  return all(arguments);
}
function del(x: any, y: any) { delete arguments[1]; return all(arguments); }
function delFirst(x: any, y: any) { delete arguments[0]; return all(arguments); }
function addKey(x: any, y: any) { (arguments as any).foo = 1; return all(arguments); }
function addIdx(x: any, y: any) { arguments[5] = "five"; return all(arguments); }
function proto(x: any, y: any) {
  Object.setPrototypeOf(arguments, { length: 99, 2: "P", 5: "Q" });
  return all(arguments);
}
// SB3: a sloppy mapped parameter store; the element is the parameter's cell.
function mapped(x: any, y: any) { y = 9; return all(arguments); }
function mappedFirst(x: any, y: any) { x = "m"; return all(arguments); }
// SB4: a length store keeps the birth word; the arm must read the slot.
function setLen(x: any, y: any) { arguments.length = 7; return all(arguments); }
function setLenShort(x: any, y: any) { arguments.length = 1; return all(arguments); }
function setLenStr(x: any, y: any) { (arguments as any).length = "2"; return all(arguments); }
function strictFn(x: any, y: any) { "use strict"; y = 9; return all(arguments); }
function strictLen(x: any, y: any) { "use strict"; arguments.length = 3; return all(arguments); }
function frz(x: any, y: any) { Object.freeze(arguments); return all(arguments); }
const cases: Array<[string, () => string]> = [
  ["base", () => base(1, 2)],
  ["base3", () => (base as any)(1, 2, 3)],
  ["strs", () => base("x", "y")],
  ["objs", () => base({ k: 1 }, [2])],
  ["undef", () => base(undefined, null)],
  ["nan", () => base(NaN, -0)],
  ["one", () => one(7)],
  ["none", () => none()],
  ["many", () => (many as any)(1, 2, 3, 4, 5, 6, 7)],
  ["getter", () => getter(1, 2)],
  ["del", () => del(1, 2)],
  ["delFirst", () => delFirst(1, 2)],
  ["addKey", () => addKey(1, 2)],
  ["addIdx", () => addIdx(1, 2)],
  ["proto", () => proto(1, 2)],
  ["mapped", () => mapped(1, 2)],
  ["mappedFirst", () => mappedFirst(1, 2)],
  ["setLen", () => setLen(1, 2)],
  ["setLenShort", () => setLenShort(1, 2)],
  ["setLenStr", () => setLenStr(1, 2)],
  ["strict", () => strictFn(1, 2)],
  ["strictLen", () => strictLen(1, 2)],
  ["frz", () => frz(1, 2)],
];
for (const [name, f] of cases) {
  let r: string;
  try {
    r = f();
  } catch (e: any) {
    r = "threw " + e.constructor.name;
  }
  console.log(name + ": " + r);
}
// Hot loop: the arm in a loop, then a birth-word change mid-run.
let s = 0;
for (let i = 0; i < 2000; i++) s += Number(String(base(i, 1)).length);
console.log("loop " + s);
