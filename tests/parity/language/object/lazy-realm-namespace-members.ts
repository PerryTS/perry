// Lazy realm step 3 (Q7-B): a namespace member function is born from its static
// record; its name and length answer from the record until its first own-key
// operation. Observed every way, in different first-operation orders.
const fns: [string, any][] = [
  ["Math.abs", Math.abs], ["Math.max", Math.max], ["Math.min", Math.min], ["Math.hypot", Math.hypot],
  ["Math.f16round", Math.f16round], ["Math.atan2", Math.atan2], ["Math.random", Math.random],
  ["JSON.parse", JSON.parse], ["JSON.stringify", JSON.stringify], ["JSON.rawJSON", (JSON as any).rawJSON],
  ["Reflect.apply", Reflect.apply], ["Reflect.ownKeys", Reflect.ownKeys], ["Reflect.defineProperty", Reflect.defineProperty],
];
// First operation: value reads only.
for (const [n, f] of fns) console.log("read", n, f.name, f.length, typeof f);
// Presence, then listing, then descriptors.
console.log("has", Math.sign.hasOwnProperty("name"), "length" in Math.trunc, Object.prototype.hasOwnProperty.call(Math.cbrt, "prototype"));
console.log("keys", Object.getOwnPropertyNames(Math.sin).join(","), Reflect.ownKeys(Math.cos).length, Object.keys(Math.tan).length);
for (const [n, f] of fns) {
  const dn: any = Object.getOwnPropertyDescriptor(f, "name");
  const dl: any = Object.getOwnPropertyDescriptor(f, "length");
  console.log("desc", n, Object.getOwnPropertyNames(f).join(","), dn.value, dn.writable, dn.enumerable, dn.configurable, dl.value, dl.writable, dl.enumerable, dl.configurable);
}
// Descriptor first on a fresh member, listing after.
const dt: any = Object.getOwnPropertyDescriptor(Math.log2, "length");
console.log("desc first", dt.value, Object.getOwnPropertyNames(Math.log2).join(","));
// Identity across reads, named and computed.
const m: any = Math;
console.log("identity", Math.floor === m["fl" + "oor"], JSON.parse === (JSON as any)["pa" + "rse"], Reflect.get === (Reflect as any)["g" + "et"]);
// Prototype chain, constructability, source text.
console.log("chain", Object.getPrototypeOf(Math.ceil) === Function.prototype, typeof Math.ceil.prototype, "prototype" in Math.ceil);
let threw = "none";
try { new (Math.round as any)(1); } catch (e) { threw = (e as Error).constructor.name; }
console.log("new", threw, Function.prototype.toString.call(Math.max), String(JSON.stringify));
console.log("call", Math.abs.call(null, -3), Math.max.apply(null, [1, 9, 4]), Reflect.apply(Math.min, null, [3, 2]));
// Writes and deletes after birth: key order, inherited name.
const c: any = Math.expm1;
c.extra = 1;
console.log("define", Object.getOwnPropertyNames(c).join(","), Object.keys(c).join(","));
delete c.name;
console.log("delete", Object.getOwnPropertyNames(c).join(","), JSON.stringify(c.name), c.length);
Object.defineProperty(Math.log10, "length", { value: 9 });
console.log("redefine", Math.log10.length, Object.getOwnPropertyNames(Math.log10).join(","));
console.log("frozen", Object.isFrozen(Math.log1p), Object.isFrozen(Object.freeze(Math.exp)), Object.getOwnPropertyNames(Math.exp).join(","));
// The namespaces themselves.
console.log("Math", Object.getOwnPropertyNames(Math).join(","));
console.log("JSON", Object.getOwnPropertyNames(JSON).join(","), "Reflect", Object.getOwnPropertyNames(Reflect).join(","));
const pi: any = Object.getOwnPropertyDescriptor(Math, "PI");
const ab: any = Object.getOwnPropertyDescriptor(Math, "abs");
console.log("ns desc", pi.value, pi.writable, pi.enumerable, pi.configurable, ab.value === Math.abs, ab.writable, ab.enumerable, ab.configurable);
console.log("tags", Object.prototype.toString.call(Math), Object.prototype.toString.call(JSON), Object.prototype.toString.call(Reflect));
