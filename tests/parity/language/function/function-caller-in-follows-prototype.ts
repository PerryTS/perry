// `caller` and `arguments` are accessors on %Function.prototype%, never own
// keys of a function, so `in` finds them exactly while the function's actual
// [[Prototype]] chain reaches %Function.prototype%.
const FP: any = Function.prototype;
const row = (label: string, f: any) => console.log(label, "caller" in f, "arguments" in f, Object.hasOwn(f, "caller"), "call" in f);
console.log("Function.prototype", "caller" in FP, "arguments" in FP, Object.hasOwn(FP, "caller"));
function target(this: any, a: number) { return a; }
const kinds: Array<[string, () => any]> = [
  ["ordinary", () => function (x: number) { return x; }],
  ["arrow", () => (x: number) => x],
  ["bound", () => target.bind(null)],
  ["bound-partial", () => target.bind(null, 1)],
  ["bound-of-bound", () => target.bind(null).bind(null)],
  ["async", () => async function () {}],
  ["generator", () => function* () {}],
  ["class", () => class {}],
  ["derived", () => class extends (class {}) {}],
  ["method", () => ({ m() {} }).m],
];
for (const [name, make] of kinds) {
  row(name, make());
  const toObj = make();
  Object.setPrototypeOf(toObj, { tag: 1 });
  row(name + " proto=obj", toObj);
  const toNull = make();
  Object.setPrototypeOf(toNull, null);
  row(name + " proto=null", toNull);
  const toFp = make();
  Object.setPrototypeOf(toFp, Object.create(FP));
  row(name + " proto=Object.create(Fp)", toFp);
}
class Base { static s() {} }
class Derived extends Base {}
row("declared class", Base);
row("declared derived", Derived);
class Detached {}
Object.setPrototypeOf(Detached, null);
row("declared class proto=null", Detached);
class Other {}
Object.setPrototypeOf(Other, { tag: 2 });
row("declared class proto=obj", Other);
const inheritsFn = Object.create(target);
row("object inheriting a function", inheritsFn);
