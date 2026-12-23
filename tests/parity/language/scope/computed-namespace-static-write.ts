// A static of a built-in constructor replaced under a run-time key is called
// from then on, or the store throws a TypeError: a call never ignores it.
const key = (s: string) => s.split("").reverse().join("");
const own: any = () => "own";
function put(o: any, k: any) {
  try { o[k] = own; } catch (e) { return (e as Error).name === "TypeError"; }
  return false;
}
console.log("Array.isArray", put(Array, key("yarrAsi")) || (Array.isArray([]) as any) === "own");
console.log("Object.keys", put(Object, key("syek")) || (Object.keys({}) as any) === "own");
console.log("Date.now", put(Date, key("won")) || (Date.now() as any) === "own");
console.log("Symbol.for", put(Symbol, key("rof")) || (Symbol.for("a") as any) === "own");
console.log("String.raw", put(String, key("war")) || (String.raw({ raw: [] } as any) as any) === "own");
console.log("Number.isInteger", put(Number, key("regetnIsi")) || (Number["isInteger"](1) as any) === "own");
console.log("Buffer.compare", put(Buffer, key("erapmoc")) || (Buffer.compare(Buffer.alloc(1), Buffer.alloc(1)) as any) === "own");
