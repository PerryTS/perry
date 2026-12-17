// R-PRIM-EQ: `x === lit` / `x !== lit` with a String, Boolean, null or
// undefined literal is decided by the values x can hold. Every arm below
// runs for some value; a wrong "never equal" claim drops a line.
const out: string[] = [];

class Node { isNode = true; }
class Other { isNode = false; toString() { return "node"; } valueOf() { return true; } }

function kind(v: any): string {
  if (v === undefined || v === null) return "nullish";
  if (v.isNode === true) return "node";
  if (typeof v === "function") return "shader";
  return "plain";
}
function wrap(o: any): string {
  const t = kind(o);
  if (t === "node") return "node";
  else if (t === "shader") return "wrapped";
  else if ("nullish" === t) return "nothing";
  return "other";
}
out.push(wrap(new Node()), wrap(() => 1), wrap(null), wrap(undefined), wrap(new Other()), wrap({}));

function eqs(v: any): string {
  const r: string[] = [];
  if (v === "x") r.push("x");
  if (v !== "x") r.push("!x");
  if (v === null) r.push("null");
  if (v === undefined) r.push("undef");
  if (v === true) r.push("true");
  if (v === false) r.push("false");
  if (v === "NaN") r.push("NaN-text");
  if (v === "0") r.push("0-text");
  return r.join(",");
}
for (const v of [
  "x", "y", "", null, undefined, true, false, NaN, -0, 0, 10n, Symbol("x"),
  {}, [], new String("x"), () => "x", new Other(),
  new Proxy({}, { get: () => "x" }), new Proxy(function () {}, {}),
]) {
  out.push(eqs(v));
}

// Number literals: NaN is never equal to itself; -0 === 0.
const nan: any = NaN, nz: any = -0;
out.push(String(nan !== NaN), String(nz === 0), String(0 === nz));

// A comparison result as the operand.
function cmp(a: any) { const c = a === "x"; return [c === true, c === false, (a === "x") !== false].join("/"); }
out.push(cmp("x"), cmp("y"));

// A value that arrives later through a store.
const box: any = { v: "a" };
function look() { return box.v === "b" ? "b-seen" : "b-not-yet"; }
out.push(look());
box.v = "b";
out.push(look());

// Through a callback.
function each(f: (x: any) => void) { f("a"); f("b"); }
each((x) => { if (x === "b") out.push("cb-b"); });

// An unknown value (argv) and an unresolved global call.
const arg: any = process.argv[2];
out.push(arg === "x" ? "argv-x" : "argv-other", arg === undefined ? "argv-undef" : "argv-set");
const g: any = (globalThis as any)["parseFloat"];
out.push(g("1.5") === "1.5" ? "same" : "differs");

console.log(out.join("\n"));
