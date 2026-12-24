// A Number key on a Node Buffer: inside it, past its end, negative, a fraction,
// and a value that converts; also through a view of a larger Buffer.
function put(target: any, key: any, value: any): any { return (target[key] = value); }
function add(target: any, key: any, value: any): any { return (target[key] += value); }
const log: string[] = [];
const converts = (n: number): any => ({ valueOf() { log.push("valueOf " + n); return n; } });
function show(name: string, b: any, whole?: any) {
  console.log(name, b.toString("hex"), Object.keys(b).length, b.length, whole ? whole.toString("hex") : "", log.join(","));
  log.length = 0;
}
function rows(name: string, make: () => [any, any?]) {
  const keys: any[] = [0, 3, 4, 100, -1, 0.5, NaN, Infinity, -0, 4294967295];
  for (const key of keys) {
    const [b, whole] = make();
    const r = put(b, key, 7);
    show(name + " number " + String(key) + " " + r + " " + String(b[key]), b, whole);
    const [c, whole2] = make();
    const o = converts(9);
    show(name + " object " + String(key) + " " + (put(c, key, o) === o) + " " + String(c[key]), c, whole2);
    const [d, whole3] = make();
    show(name + " add " + String(key) + " " + String(add(d, key, 2)), d, whole3);
  }
  for (const value of [256, -1, 1.9, "12", "x", null, undefined, true, NaN, [5]] as any[]) {
    const [b, whole] = make();
    put(b, 1, value);
    show(name + " value " + String(value) + " " + typeof value, b, whole);
  }
  const [t] = make();
  for (const value of [Symbol("s"), { valueOf() { throw new RangeError("mine"); } }, 1n] as any[]) {
    for (const key of [0, 50, -1, 0.5]) {
      try { put(t, key, value); console.log(name, "no error", String(key)); }
      catch (e: any) { console.log(name, e.name, String(key)); }
    }
  }
  show(name + " after errors", t);
}
rows("from", () => [Buffer.from([1, 2, 3, 4])]);
rows("alloc", () => [Buffer.alloc(4, 5)]);
rows("subarray", () => { const w = Buffer.from([10, 11, 12, 13, 14, 15, 16, 17]); return [w.subarray(2, 6), w]; });
rows("over an ArrayBuffer", () => { const a = new ArrayBuffer(8); return [Buffer.from(a, 1, 4), Buffer.from(a)]; });
rows("Uint8Array", () => { const w = Buffer.from([10, 11, 12, 13, 14, 15]); const u: any = new Uint8Array(w.buffer, w.byteOffset + 1, 4);
  Object.defineProperty(u, "toString", { value: () => Buffer.from(u).toString("hex"), enumerable: false }); return [u, w]; });
let grown: any = Buffer.alloc(64);
for (let round = 0; round < 3; round++) for (let i = -2; i < 70; i++) grown[i] = i * 5 + round;
show("loop", grown);
