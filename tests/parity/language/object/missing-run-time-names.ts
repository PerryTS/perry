// Names built at run time that an object lacks: read, `in`, `Object.hasOwn`, and the same names once some object, a prototype or a class has them.
const late = (s: string): string => s.split("").reverse().join("").split("").reverse().join("");
const show = (what: string, o: any, k: any): void => {
  let read: unknown;
  try { read = o[k]; } catch (e) { read = (e as Error).name; }
  console.log(what, String(k), typeof read === "function" ? "function" : String(read), k in o, Object.hasOwn(o, k), Object.prototype.hasOwnProperty.call(o, k));
};
const parsed: any = JSON.parse('{"id":1,"name":"n","ab":2,"long name with spaces":3}');
const literal: any = { id: 1, name: "n" };
const grown: any = {}; for (const k of ["id", "name", "ab"]) grown[late(k)] = k;
const many: any = {}; for (let i = 0; i < 40; i++) many["key" + i] = i;
const bare: any = Object.create(null); bare.id = 1;
const child: any = Object.create(parsed); child.own = 1;
const objects: [string, any][] = [["parsed", parsed], ["literal", literal], ["grown", grown], ["many", many], ["bare", bare], ["child", child], ["empty", {}]];

// Before anything has touched Object.prototype.
for (const [what, o] of objects) for (const k of ["zq", "zqx", "never1", "neverSeenBefore", "nämé", "\ud83d\ude00x", "\ud800", "x".repeat(70), "12", "007", "4294967296", "12345678901", "-1", "1.5", "#zq", "@@zq", " "]) show(what, o, late(k) + (k === "\ud800" ? "" : ""));
// Names that are there, by a text made late.
for (const [what, o] of objects) for (const k of ["id", "ab", "name", "long name with spaces", "own", "key7", "key39", "key40"]) show(what, o, late(k));
// What Object.prototype gives.
for (const [what, o] of objects) for (const k of ["toString", "constructor", "hasOwnProperty", "valueOf", "isPrototypeOf", "toLocaleString"]) show(what, o, late(k));
show("proto", bare, late("__proto__"));

// A name that no object has, until one has it.
const lacking: any = JSON.parse('{"a":1}');
for (const k of ["p1", "laterName1", "y".repeat(80)]) {
  const other: any = {}, key = (): string => late(k);
  show("before", lacking, key());
  other[key()] = 5; show("other has it", lacking, key()); show("other", other, key());
  lacking[key()] = 6; show("has it", lacking, key());
  delete lacking[key()]; show("deleted", lacking, key());
  lacking[key()] = undefined; show("undefined", lacking, key());
}
// On a prototype: a value, a getter, a method of a class, a static member.
const base: any = { [late("fromBase")]: 1, get [late("viaGetter")]() { return this.v; } };
const heir: any = Object.create(base); heir.v = 9;
for (const k of ["fromBase", "viaGetter", "fromNobody"]) show("heir", heir, late(k));
base[late("fromNobody")] = 2; show("heir", heir, late("fromNobody"));
Object.setPrototypeOf(heir, null); show("no base", heir, late("fromBase"));
class A { field = 1; #hidden = 2; static count = 3; method(): number { return this.#hidden; } get half(): number { return 0.5; } [late("computedMethod")](): void {} }
class B extends A { other = 4; }
for (const k of ["field", "#hidden", "method", "half", "computedMethod", "other", "nothingLikeIt", "count"]) { show("A", new A(), late(k)); show("B", new B(), late(k)); show("A itself", A, late(k)); }

// Other receivers.
class List extends Array { extra = 1; }
const proxy: any = new Proxy({ real: 1 } as any, { get: (t, k) => k === "magic1" ? "trap" : t[k], has: (t, k) => k === "magic1" || k in t });
const args = (function () { return arguments; })() as any;
for (const k of ["length", "lengthOfIt", "magic1", "size", "message", "callee1"]) {
  show("array", [1, 2], late(k)); show("list", new List(), late(k)); show("map", new Map(), late(k)); show("error", new Error("m"), late(k));
  show("proxy", proxy, late(k)); show("arguments", args, late(k)); show("function", show, late(k) === "length" ? "lengths" : late(k)); show("date", new Date(0), late(k)); show("bytes", new Uint8Array(2), late(k));
}
process.env[late("PERRY_LATE_NAME")] = "set"; show("env", process.env, late("PERRY_LATE_NAME")); show("env", process.env, late("PERRY_LATE_NAME_2"));
show("global", globalThis, late("noSuchGlobal1"));

// Counting words, and sets of seen names.
const counts: any = {}; let fresh = 0;
for (let i = 0; i < 3000; i++) { const w = "w" + (i * 7919) % 1009; if (counts[w] === undefined) { counts[w] = 0; fresh++; } counts[w]++; }
let absent = 0; for (let i = 0; i < 3000; i++) { const w = "w" + i; if (!(w in counts)) absent++; if (Object.hasOwn(counts, w) !== i < 1009) console.log("wrong", w); }
console.log(fresh, absent, Object.keys(counts).length, counts.w1, counts["w" + 1008]);
