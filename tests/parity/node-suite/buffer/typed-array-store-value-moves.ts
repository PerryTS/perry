// `r = (view[key] = object)` is the object, also when the store runs program
// code (a setter, the object's valueOf) that allocates enough to move it.
let sink: any[] = [];
let seen: any;
function churn() {
  for (let round = 0; round < 4; round++) {
    sink = [];
    for (let i = 0; i < 40000; i++) sink.push({ i, s: "x" + i });
  }
}
function make(n: number): any {
  return { n, tag: "v" + n, valueOf() { churn(); return 1; } };
}
Object.defineProperty(Object.getPrototypeOf(Uint8Array.prototype), "named", {
  set(v: any) { churn(); seen = v; }, configurable: true,
});
function byte(view: Uint8Array, key: any, n: number) { const r: any = (view[key] = make(n)); churn(); return r; }
function byteAt(view: Uint8Array, key: number, n: number) { const r: any = (view[key] = make(n)); churn(); return r; }
function buffer(view: Buffer, key: any, n: number) { const r: any = (view[key] = make(n)); churn(); return r; }
function double(view: Float64Array, key: any, n: number) { const r: any = (view[key] = make(n) as any); churn(); return r; }
function any(view: any, key: any, n: number) { const r = (view[key] = make(n)); churn(); return r; }
const symbol = Symbol("s");
const proxy = new Proxy({} as any, { set(_t, _k, v) { churn(); seen = v; return true; } });
const u8 = new Uint8Array(4), buf = Buffer.alloc(4), f64 = new Float64Array(4);
function check(label: string, r: any, n: number, setter: boolean) {
  console.log(label, r.n === n, r.tag === "v" + n, setter ? r === seen : true);
}
let n = 0;
for (const key of [0, 9, 1.5, "named"] as any[]) {
  const setter = key === "named", k = String(key);
  n++; check("byte " + k, byte(u8, key, n), n, setter);
  n++; check("buffer " + k, buffer(buf, key, n), n, setter);
  n++; check("double " + k, double(f64, key, n), n, setter);
  n++; check("any " + k, any(u8, key, n), n, setter);
  n++; check("proxy " + k, any(proxy, key, n), n, true);
  if (!setter) { n++; check("byteAt " + k, byteAt(u8, key, n), n, false); }
}
n++; check("symbol", any(u8, symbol, n), n, false);

// The other receivers of the same untyped store.
const inherited = { set(v: any) { churn(); seen = v; }, configurable: true };
Object.defineProperty(Array.prototype, "inArray", inherited);
Object.defineProperty(Map.prototype, "inMap", inherited);
class Base { static set own(v: any) { churn(); seen = v; } set field(v: any) { churn(); seen = v; } }
class Derived extends Base {}
const converted = { toString() { churn(); return "converted"; } };
const own: any = { set own(v: any) { churn(); seen = v; } };
const args: any = (function (..._x: any[]) { return arguments; })(1, 2);
for (const [label, target, key, setter] of [
  ["array setter", [], "inArray", true], ["array key", [], converted, false],
  ["array grow", [], 70000, false], ["class own", Base, "own", true],
  ["class inherited", Derived, "own", true], ["class key", Base, converted, false],
  ["instance", new Base(), "field", true], ["map", new Map(), "inMap", true],
  ["object own", own, "own", true], ["object inherited", Object.create(own), "own", true],
  ["object key", {}, converted, false], ["arguments", args, 0, false],
  ["arguments key", args, converted, false],
] as any[]) { n++; check(label, any(target, key, n), n, setter); }

// Keys and receivers the compiler knows more about.
function stringKey(view: Uint8Array, key: string, n: number) { const r = ((view as any)[key] = make(n)); churn(); return r; }
function dotKey(view: Float64Array, n: number) { const r = ((view as any).named = make(n)); churn(); return r; }
function localDouble(key: any, n: number) { const view = new Float64Array(4); const r: any = (view[key] = make(n) as any); churn(); return r; }
function localByte(key: number, n: number) { const view = new Uint8Array(4); const r: any = (view[key] = make(n) as any); churn(); return r; }
function clamped(view: Uint8ClampedArray, n: number) { const r: any = (view[1] = make(n) as any); churn(); return r; }
n++; check("string key", stringKey(u8, "named", n), n, true);
n++; check("dot key", dotKey(f64, n), n, true);
n++; check("local double", localDouble(9, n), n, false);
n++; check("local byte", localByte(1, n), n, false);
n++; check("clamped", clamped(new Uint8ClampedArray(4), n), n, false);
