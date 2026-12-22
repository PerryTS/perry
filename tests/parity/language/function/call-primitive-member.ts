// A call of a member whose value is a primitive throws a TypeError (ECMA-262
// 13.3.6.2 step 4), whatever the arguments: `Object.name(o)` (a string) used
// to answer undefined when an argument was an object.
const o = {};
function foo() {}
class C {}
const ns: any = Object;
const k = "name";
const holder: any = { s: "str", t: true, n: NaN, big: 10n, num: 3 };
function t(lbl: string, f: () => any) {
  try { const v = f(); console.log(lbl, "returned", typeof v); }
  catch (e) { console.log(lbl, (e as Error).constructor.name); }
}
t("Object.name(o)", () => (Object as any).name(o));
t("Object.name(o, 1)", () => (Object as any).name(o, 1));
t("Object.name(1)", () => (Object as any).name(1));
t("Object.length(o)", () => (Object as any).length(o));
t("Array.name(o)", () => (Array as any).name(o));
t("Map.name(o)", () => (Map as any).name(o));
t("Function.name(o)", () => (Function as any).name(o));
t("foo.name(o)", () => (foo as any).name(o));
t("C.name(o)", () => (C as any).name(o));
t("ns.name(o)", () => ns.name(o));
t("Object[k](o)", () => (Object as any)[k](o));
t("Number.NaN(o)", () => (Number as any).NaN(o));
t("Math.PI(o)", () => (Math as any).PI(o));
t("Symbol.iterator(o)", () => (Symbol as any).iterator(o));
t("holder.s(o)", () => holder.s(o));
t("holder.t(o)", () => holder.t(o));
t("holder.n(o)", () => holder.n(o));
t("holder.big(o)", () => holder.big(o));
t("holder.num(o)", () => holder.num(o));
let after = 0;
try { (Object as any).name(o); after = 1; } catch (e) { console.log("caught", e instanceof TypeError); }
console.log("after", after);
// A member redefined to a function is called.
Object.defineProperty(foo, "name", { value: (x: any) => x === o ? "own" : "other", configurable: true });
t("redefined foo.name(o)", () => (foo as any).name(o));
console.log((foo as any).name(o));
