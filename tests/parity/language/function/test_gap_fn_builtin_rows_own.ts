// BLTROWS witness: built-in function objects (ECMA-262 clause 18, 10.3
// CreateBuiltinFunction) own exactly `length` and `name`; a built-in
// constructor also owns a non-writable `prototype`; their [[Prototype]] is
// %Function.prototype%. Read through every own/in/get observer, cold and in
// a loop over the same receivers.
const getter: any = Object.getOwnPropertyDescriptor(Map.prototype, "size")!.get;
const fns: any[] = [Math.max, Object.keys, parseInt, Array.prototype.push, JSON.stringify, String.prototype.slice,
  Array, Object, Promise, Proxy, Symbol, Map, Function, Error, getter, Array.isArray, Number.isInteger];
const names = ["Math.max", "Object.keys", "parseInt", "Array.prototype.push", "JSON.stringify", "String.prototype.slice",
  "Array", "Object", "Promise", "Proxy", "Symbol", "Map", "Function", "Error", "get size", "Array.isArray", "Number.isInteger"];
function desc(f: any, k: string): string {
  const d = Object.getOwnPropertyDescriptor(f, k);
  if (!d) return k + ":none";
  return k + ":" + (typeof d.value === "object" || typeof d.value === "function" ? typeof d.value : String(d.value)) + "/" + d.writable + d.enumerable + d.configurable;
}
const keys = ["prototype", "name", "length", "call", "foo", "constructor", "toString"];
for (let i = 0; i < fns.length; i++) {
  const f = fns[i];
  const own = keys.map((k) => (f.hasOwnProperty(k) ? 1 : 0)).join("");
  const inn = keys.map((k) => (k in f ? 1 : 0)).join("");
  const hown = keys.map((k) => (Object.hasOwn(f, k) ? 1 : 0)).join("");
  console.log(names[i], Object.getOwnPropertyNames(f).slice(0, 3).join(","), own, inn, hown,
    desc(f, "length"), desc(f, "name"), desc(f, "prototype"),
    Object.getPrototypeOf(f) === Function.prototype, typeof f.prototype, f.name, f.length,
    f.call === Function.prototype.call, Object.keys(f).length);
}
// Hot loops: the same receivers through the probe paths.
let o = 0, n = 0, g = 0, h = 0;
for (let i = 0; i < 20000; i++) {
  const f = fns[i % fns.length];
  if (f.hasOwnProperty("prototype")) o++;
  if ("prototype" in f) n++;
  if (f.prototype !== undefined) g++;
  if (f.hasOwnProperty("length") && "name" in f && !("foo" in f) && "call" in f) h++;
}
console.log("loop", o, n, g, h);
const mm: any = Math.max;
let a = 0, b = 0, c = 0, d = 0;
for (let i = 0; i < 20000; i++) {
  if (mm.hasOwnProperty("prototype")) a++;
  if ("prototype" in mm) b++;
  if (mm.prototype === undefined) c++;
  if (mm.hasOwnProperty("name") && mm.length === 2) d++;
}
console.log("max", a, b, c, d);
const AA: any = Array;
let e = 0, f2 = 0, g2 = 0;
for (let i = 0; i < 20000; i++) {
  if (AA.hasOwnProperty("prototype")) e++;
  if ("prototype" in AA && "isArray" in AA) f2++;
  if (AA.prototype === Array.prototype) g2++;
}
console.log("Array", e, f2, g2);
for (const f of [Math.max, Array, Symbol, Proxy]) {
  try { Reflect.construct(f, [], Object); console.log("construct ok", f.name); } catch (err: any) { console.log("construct", f.name, err instanceof TypeError); }
}
try { new (Math.max as any)(); console.log("new max ok"); } catch (err: any) { console.log("new max", err instanceof TypeError); }
try { new (Symbol as any)(); console.log("new Symbol ok"); } catch (err: any) { console.log("new Symbol", err instanceof TypeError); }
try { (Array as any).prototype = 5; console.log("assign", Array.prototype === (Array as any).prototype); } catch (err: any) { console.log("assign threw"); }
