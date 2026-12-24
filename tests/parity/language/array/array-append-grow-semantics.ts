// R-APPEND-GROW keeps the exact [[Set]] for every append that is not a plain
// one: integrity levels, a non-writable length, index accessors reached
// through the receiver's own prototype, holes, the length ceiling, typed
// arrays and array-likes. Module code is strict: a rejected write throws.

function full(n: number): any[] {
  const a: any[] = [];
  for (let i = 0; i < n; i++) a[i] = i;
  return a;
}

function tryStore(label: string, a: any, i: number, v: any): void {
  try {
    a[i] = v;
    console.log(label, "stored", a.length, a[i]);
  } catch (e) {
    console.log(label, (e as Error).constructor.name, a.length);
  }
}

// Integrity levels, at capacity (16) and below it.
for (const n of [16, 5]) {
  tryStore("frozen", Object.freeze(full(n)), n, "x");
  tryStore("sealed", Object.seal(full(n)), n, "x");
  tryStore("nonext", Object.preventExtensions(full(n)), n, "x");
  const sealedOverwrite = Object.seal(full(n));
  tryStore("sealed-overwrite", sealedOverwrite, n - 1, "y");
}

// A non-writable length rejects the append but not an overwrite.
for (const n of [16, 4]) {
  const a = full(n);
  Object.defineProperty(a, "length", { writable: false });
  tryStore("ro-length-append", a, n, "x");
  tryStore("ro-length-overwrite", a, 0, "y");
}

// An index setter on the receiver's own prototype intercepts the append.
for (const n of [16, 3]) {
  const log: string[] = [];
  const proto = Object.create(Array.prototype);
  Object.defineProperty(proto, String(n), {
    set(v: any) { log.push("set " + v); },
    get() { return "from-proto"; },
    configurable: true,
  });
  const a = full(n);
  Object.setPrototypeOf(a, proto);
  a[n] = "x";
  console.log("proto-setter", n, a.length, log.join(","), a[n]);
  a[n + 1] = "y";
  console.log("proto-after", n, a.length, a[n + 1], Object.prototype.hasOwnProperty.call(a, n));
}

// A subclass with an index accessor on its prototype.
class Watched extends Array<any> {}
Object.defineProperty(Watched.prototype, "16", {
  set(v: any) { console.log("watched set", v); },
  configurable: true,
});
const w = new Watched();
for (let i = 0; i < 16; i++) w[i] = i;
w[16] = "intercepted";
console.log("watched", w.length, w[16]);

// Holes: a key past the length at capacity leaves a hole, no growth by one.
for (const n of [16, 0, 7]) {
  const a = full(n);
  a[n + 2] = "gap";
  console.log("hole", n, a.length, n + 1 in a, a[n + 1], a[n + 2]);
  a[n + 1] = "fill";
  console.log("fill", n, a.length, a[n + 1], Object.keys(a).length);
}

// Near the length ceiling the helper declines (it never grows past 1e8
// elements), so those appends keep the exact store; main cannot yet set
// `length` to 2^32 - 2 (RangeError), so that case is not in this file.

// Typed arrays never grow: an append at the length is dropped.
const u8 = new Uint8Array(4);
for (let i = 0; i < 6; i++) u8[i] = i + 1;
console.log("u8", u8.length, u8[3], u8[4]);
const f64 = new Float64Array(2);
f64[f64.length] = 9;
console.log("f64", f64.length, f64[2]);

// An array-like object takes the ordinary property path.
const like: any = { length: 0 };
for (let i = 0; i < 20; i++) like[i] = i;
console.log("array-like", like.length, like[19]);

// Reflect.set reports the rejection instead of throwing.
console.log("reflect-frozen", Reflect.set(Object.freeze(full(16)), 16, 1));
console.log("reflect-plain", Reflect.set(full(16), 16, 1));

// A getter-defined element stays an accessor after the array grows.
const acc = full(15);
Object.defineProperty(acc, 3, { get() { return "g"; }, enumerable: true, configurable: true });
for (let i = 15; i < 40; i++) acc[i] = i;
console.log("accessor", acc.length, acc[3], acc[39]);
