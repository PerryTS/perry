// A builtin accessor getter taken as a value (a property descriptor's `get`,
// `__lookupGetter__`) and called with a receiver runs its steps on that
// receiver: `%TypedArray%.prototype.buffer`'s getter hands out the view's
// buffer, so a transfer of it detaches the view (length 0, every element read
// `undefined`, every store dropped). Each detach case runs for a view whose
// elements live inline (8 bytes) and one past 4096 bytes, through call,
// apply, Reflect.apply, a bound copy, Reflect.get with a receiver and
// __lookupGetter__, called directly and from an async function; Reflect.get
// and super.buffer at the site; then other
// getters of the realm, by value.
const TAP = Object.getPrototypeOf(Uint8Array.prototype);
const bufGet: any = Object.getOwnPropertyDescriptor(TAP, "buffer")!.get;
const ways: [string, (t: any) => any][] = [
  ["call", (t) => bufGet.call(t)],
  ["apply", (t) => bufGet.apply(t, [])],
  ["Reflect.apply", (t) => Reflect.apply(bufGet, t, [])],
  ["bind", (t) => bufGet.bind(t)()],
  ["Reflect.get", (t) => Reflect.get(TAP, "buffer", t)],
  ["lookupGetter", (t) => (Object.prototype as any).__lookupGetter__.call(t, "buffer").call(t)],
];
function small(get: (t: any) => any) {
  const t = new Uint8Array(8);
  for (let i = 0; i < 8; i++) t[i] = i + 1;
  get(t).transfer();
  let u = 0, s = 0;
  for (let i = 0; i < 8; i++) { if (t[i] === undefined) u++; else s += t[i]; }
  t[1] = 9;
  return `len ${t.length} undef ${u} sum ${s} after-store ${t[1]}`;
}
function large(get: (t: any) => any) {
  const t = new Float64Array(1024);
  for (let i = 0; i < 1024; i++) t[i] = 1;
  get(t).transfer();
  let u = 0, s = 0;
  for (let i = 0; i < 1024; i++) { if (t[i] === undefined) u++; else s += t[i]; }
  for (let i = 0; i < 1024; i++) t[i] = 2;
  return `len ${t.length} undef ${u} sum ${s} after-store ${t[1000]}`;
}
const run = async (f: () => string) => f();
for (const [name, get] of ways) {
  console.log(name, "small", small(get));
  console.log(name, "large", large(get));
  console.log(name, "small async", await run(() => small(get)));
  console.log(name, "large async", await run(() => large(get)));
}
// The descriptor read inside the function that detaches (gc's shape), called
// from an async function and directly.
function inside(n: number) {
  const t = new Uint8Array(n);
  const get: any = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array.prototype), "buffer")!.get;
  get.call(t).transfer();
  let u = 0;
  for (let i = 0; i < n; i++) if (t[i] === undefined) u++;
  t[0] = 1;
  return `len ${t.length} undef ${u} after-store ${t[0]}`;
}
const tryit = async (name: string, f: () => any) => { try { console.log(name, await f()); } catch (e: any) { console.log(name, "threw", e instanceof TypeError); } };
await tryit("inside small", () => inside(8));
await tryit("inside large", () => inside(8192));
console.log("inside direct", inside(8), inside(8192));
// Other getters of the realm, by value.
const g = (o: any, k: string | symbol) => Object.getOwnPropertyDescriptor(o, k)!.get as any;
function others() {
  const t = new Int16Array(6).subarray(2);
  console.log("length", g(TAP, "length").call(t) + 1, "byteLength", g(TAP, "byteLength").call(t) * 2, "byteOffset", g(TAP, "byteOffset").call(t));
  console.log("tag", g(TAP, Symbol.toStringTag).call(t), String(g(TAP, Symbol.toStringTag).call({})), String(g(TAP, Symbol.toStringTag).call(3)));
  const ab = new ArrayBuffer(12);
  console.log("ab byteLength", g(ArrayBuffer.prototype, "byteLength").call(ab) + 1);
  const mp = new Map([[1, 2], [3, 4]]);
  const st = new Set([1]);
  console.log("map size", g(Map.prototype, "size").call(mp) + 1, "set size", g(Set.prototype, "size").call(st) + 1);
  try { g(Map.prototype, "size").call(st); console.log("no throw"); } catch (e: any) { console.log("map size on a set:", e instanceof TypeError); }
  const re = /a+/gi;
  console.log("flags", g(RegExp.prototype, "flags").call(re).length, g(RegExp.prototype, "flags").call({ global: true, sticky: 1 }), "source", g(RegExp.prototype, "source").call(re).toUpperCase());
  const sp = g(Array, Symbol.species);
  const o = { k: 1 };
  console.log("species", sp.call(Array) === Array, sp.call(o) === o, sp.call(o).k + 1);
  const u = new URL("https://example.com/a?b=1");
  console.log("url", g(URL.prototype, "pathname").call(u).length, g(URL.prototype, "href").call(u).toUpperCase());
  console.log("description", g(Symbol.prototype, "description").call(Symbol("zz")).repeat(2));
  console.log("proto", g(Object.prototype, "__proto__").call(t) === Int16Array.prototype);
  return "";
}
others();
await run(others);
// Reflect.get with a receiver and `super.buffer` written at the site (no
// helper in between): the getter runs on the receiver, so the transfer
// detaches it.
class V8 extends Uint8Array {
  buf(): any { return super.buffer; }
  len(): number { return super.length; }
}
function viaReflect(n: number) {
  const t = new Uint8Array(n);
  for (let i = 0; i < n; i++) t[i] = 1;
  (Reflect.get(TAP, "buffer", t) as any).transfer();
  let u = 0, s = 0;
  for (let i = 0; i < n; i++) { if (t[i] === undefined) u++; else s += t[i]; }
  for (let i = 0; i < n; i++) t[i] = 3;
  return `len ${t.length} undef ${u} sum ${s} after-store ${t[n - 1]}`;
}
function viaSuper(n: number) {
  const t = new V8(n);
  for (let i = 0; i < n; i++) t[i] = 1;
  const before = t.len();
  t.buf().transfer();
  let u = 0, s = 0;
  for (let i = 0; i < n; i++) { if (t[i] === undefined) u++; else s += t[i]; }
  for (let i = 0; i < n; i++) t[i] = 3;
  return `before ${before} len ${t.length} super-len ${t.len()} undef ${u} sum ${s} after-store ${t[n - 1]}`;
}
for (const n of [8, 8192]) {
  console.log("Reflect.get site", n, viaReflect(n), await run(() => viaReflect(n)));
  console.log("super.buffer", n, viaSuper(n), await run(() => viaSuper(n)));
}
// Reflect.get with other receivers and getters keeps its answers.
function reflectOthers() {
  const t = new Int16Array(6).subarray(2);
  const mp = new Map([[1, 2]]);
  console.log("R length", (Reflect.get(TAP, "length", t) as number) + 1, "byteOffset", Reflect.get(TAP, "byteOffset", t), "own proto", Reflect.get(Int16Array.prototype, "byteLength", t));
  console.log("R size", (Reflect.get(Map.prototype, "size", mp) as number) + 1, "R proto", Reflect.get(Object.prototype, "__proto__", t) === Int16Array.prototype);
  console.log("R tag", Reflect.get(TAP, Symbol.toStringTag, t), String(Reflect.get(TAP, Symbol.toStringTag, {})));
  try { Reflect.get(TAP, "length", {}); console.log("no throw"); } catch (e: any) { console.log("R length on {}:", e instanceof TypeError); }
  try { Reflect.get(Map.prototype, "size", new Set()); console.log("no throw"); } catch (e: any) { console.log("R size on a set:", e instanceof TypeError); }
  const keep = new Float64Array(4);
  keep[3] = 2;
  console.log("R buffer kept", (Reflect.get(TAP, "buffer", keep) as ArrayBuffer).byteLength, keep.length, keep[3] + 1);
  return "";
}
reflectOthers();
await run(reflectOthers);
// `super.buffer` in a method whose home object inherits from
// %TypedArray%.prototype, called with a plain view as `this`.
const home: any = { b() { return super.buffer; }, n() { return super.length; } };
Object.setPrototypeOf(home, TAP);
function viaHome(n: number) {
  const t = new Uint8Array(n);
  for (let i = 0; i < n; i++) t[i] = 1;
  const before = home.n.call(t);
  home.b.call(t).transfer();
  let u = 0, s = 0;
  for (let i = 0; i < n; i++) { if (t[i] === undefined) u++; else s += t[i]; }
  for (let i = 0; i < n; i++) t[i] = 3;
  return `before ${before} len ${t.length} undef ${u} sum ${s} after-store ${t[n - 1]}`;
}
for (const n of [8, 8192]) console.log("home super.buffer", n, viaHome(n), await run(() => viaHome(n)));
// The same at fixed sizes (a view born with its length: the facts may keep
// that length only while nothing detaches it), 8 bytes and 8 KiB.
function fixedReflect8() {
  const t = new Uint8Array(8);
  for (let i = 0; i < 8; i++) t[i] = i;
  (Reflect.get(TAP, "buffer", t) as any).transfer();
  let s = 0;
  for (let i = 0; i < 8; i++) s += t[i] ?? 100;
  for (let i = 0; i < 8; i++) t[i] = 7;
  return `len ${t.length} sum ${s} after-store ${t[7]}`;
}
function fixedReflect8k() {
  const t = new Float64Array(1024);
  for (let i = 0; i < 1024; i++) t[i] = 1;
  (Reflect.get(TAP, "buffer", t) as any).transfer();
  let s = 0;
  for (let i = 0; i < 1024; i++) s += t[i] ?? 100;
  for (let i = 0; i < 1024; i++) t[i] = 7;
  return `len ${t.length} sum ${s} after-store ${t[1023]}`;
}
function fixedCall8() {
  const t = new Uint8Array(8);
  for (let i = 0; i < 8; i++) t[i] = i;
  bufGet.call(t).transfer();
  let s = 0;
  for (let i = 0; i < 8; i++) s += t[i] ?? 100;
  t[3] = 7;
  return `len ${t.length} sum ${s} after-store ${t[3]}`;
}
function fixedHome8k() {
  const t = new Uint8Array(8192);
  for (let i = 0; i < 8192; i++) t[i] = 1;
  home.b.call(t).transfer();
  let s = 0;
  for (let i = 0; i < 8192; i++) s += t[i] ?? 100;
  for (let i = 0; i < 8192; i++) t[i] = 7;
  return `len ${t.length} sum ${s} after-store ${t[8191]}`;
}
console.log("fixed", fixedReflect8(), fixedReflect8k(), fixedCall8(), fixedHome8k());
console.log("fixed async", await run(fixedReflect8), await run(fixedReflect8k), await run(fixedCall8), await run(fixedHome8k));
