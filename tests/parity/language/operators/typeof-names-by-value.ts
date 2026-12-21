// R-TYPEOF-STR: `typeof x` is the set of type names of what x can hold.
// Each stored typeof result is compared later; every line prints the
// name that runs.
const names = ["undefined", "object", "boolean", "number", "string", "symbol", "function", "bigint"];

function which(v: any): string {
  const t = typeof v;
  for (const n of names) {
    if (t === n) return n;
  }
  return "none";
}
class C {}
function plain() {}
const values: any[] = [
  undefined, null, true, 1, NaN, -0, "s", Symbol("s"), 10n,
  {}, [], new String("s"), () => 1, plain, C, Math.max,
  new Proxy({}, {}), new Proxy(function () {}, {}), new Proxy(C, {}),
];
for (const v of values) console.log(which(v));

// The getValueType shape: typeof decides when the field read may miss.
class Shape { get isNode(): any { return (globalThis as any).__flag; } }
function getValueType(value: any) {
  if (value === undefined || value === null) return null;
  const typeOf = typeof value;
  if (value.isNode === true) return "node";
  else if (typeOf === "number") return "float";
  else if (typeOf === "function") return "shader";
  return "other";
}
console.log(getValueType(new Shape()), getValueType(1), getValueType(() => 1), getValueType(null));

// typeof of an undeclared name.
const u = typeof (globalThis as any).notDeclaredAnywhere;
console.log(u === "undefined" ? "undeclared-undefined" : u);
