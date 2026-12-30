// The loop keeps the address of the array elements, not the array. On wasm that address
// is the boxed array plus 24 with its tag left on, and the collector has to know it.
// Each call into the interpreter allocates; under PHEAP_STRESS=everyalloc it collects.
const typeOfThis = new Function("a", "return typeof this;");
const primitives: unknown[] = [5, "str", true, Symbol.for("sym"), 10n];
for (const prim of primitives) {
  let kind: string;
  try {
    kind = typeOfThis.call(prim, 1);
  } catch (e) {
    kind = "threw " + (e as Error).constructor.name;
  }
  console.log("call", typeof prim, kind);
}
const churn = new Function("n", "const k = []; for (let i = 0; i < n; i++) k.push([i, String(i)]); return k.length;");
function sum(): number {
  const rows = ["one", "two", "three", "four"].map((s) => s + "!");
  let total = 0;
  for (const row of rows) total += (churn(20000) as number) + row.length;
  return total;
}
console.log("sum", sum());
