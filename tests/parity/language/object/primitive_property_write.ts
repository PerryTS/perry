// A write to a property of a primitive in strict code: a setter on the
// prototype chain runs with the primitive as `this`; every other write throws,
// since the primitive cannot hold the property.
export {};
const attempt = (label: string, run: () => any) => {
  try { console.log(label, "ok", String(run())); } catch (error: any) { console.log(label, `${error.name}: ${error.message}`); }
};
function put(base: any, key: any, value: any) { base[key] = value; return "stored"; }
function dot(base: any, value: any) { base.named = value; return "stored"; }

const symbol = Symbol("k");
const bases: any[] = ["x", "a longer string", "", 1, 0, -0, 1.5, NaN, 1e21, true, false, 1n, Symbol("p"), Symbol()];
for (const base of bases) {
  for (const key of ["foo", 0, 5, "0", "01", 1.5, "length", symbol, Symbol.iterator, "toString"] as any[]) {
    attempt(`${typeof base} ${String(key)}`, () => put(base, key, "z"));
  }
  attempt(`${typeof base} dot`, () => dot(base, 1));
}
attempt("undefined", () => put(undefined, "a", 1));
attempt("null", () => put(null, 0, 1));

// Values whose type the compiler knows, and the other forms of assignment.
attempt("typed string index", () => { const v = "abc"; (v as any)[1] = "z"; });
attempt("typed string length", () => { const v = "abc"; (v as any).length = 1; });
attempt("typed string name", () => { const v = "abc"; (v as any).foo = 1; });
attempt("typed number", () => { const v = 5; (v as any).foo = 1; });
attempt("typed boolean", () => { const v = true; (v as any).foo = 1; });
attempt("typed bigint", () => { const v = 3n; (v as any).foo = 1; });
attempt("typed symbol", () => { (symbol as any).foo = 1; });
attempt("update", () => { const v: any = "x"; v.n++; });
attempt("compound", () => { const v: any = 5; v.n += 1; });
attempt("logical", () => { const v: any = 5; v.n ??= 1; });
attempt("destructured", () => { const v: any = "abc"; [v.q] = [1]; });
attempt("object key", () => put("abc", { toString() { return "ok"; } }, 1));
attempt("nested", () => { const holder: any = { n: "abc" }; holder.n[0] = 1; });

// The prototype chain is asked first.
const seen: string[] = [];
for (const [Base, base] of [[String, "abc"], [Number, 7], [Boolean, true], [BigInt, 2n], [Symbol, Symbol("q")]] as any[]) {
  const prototype = Base.prototype;
  const setter = { configurable: true, set(this: any, v: any) { seen.push(`${typeof this} ${String(this)} ${v}`); } };
  Object.defineProperty(prototype, "accessor", setter);
  Object.defineProperty(prototype, symbol, setter);
  Object.defineProperty(prototype, "getter", { configurable: true, get() { return 1; } });
  Object.defineProperty(prototype, "solid", { configurable: true, value: 1 });
  Object.defineProperty(prototype, "simple", { configurable: true, writable: true, value: 1 });
  for (const key of ["accessor", symbol, "getter", "solid", "simple"]) attempt(`${typeof base} ${String(key)}`, () => put(base, key, "v"));
  attempt(`${typeof base} dot accessor`, () => { base.accessor = "d"; });
  for (const key of ["accessor", symbol, "getter", "solid", "simple"]) delete prototype[key];
}
console.log(seen.join("\n"));
attempt("symbol description", () => put(symbol, "description", "z"));
attempt("__proto__", () => { const v: any = "x"; v.__proto__ = {}; return Object.getPrototypeOf(v) === String.prototype; });

// The write leaves the value and the wrapper object behaves as before.
const text: any = "abc";
attempt("unchanged", () => { try { text[0] = "z"; } catch {} return text; });
const boxed: any = Object("abc");
boxed.extra = 1;
attempt("boxed", () => boxed.extra);
attempt("boxed index", () => Reflect.set(boxed, 0, "z"));
