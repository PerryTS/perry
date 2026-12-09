function show(label: string, r: any) {
  console.log(label + " -> " + r[Symbol.toStringTag] + " [" + Array.from(r).join(",") + "]");
}
function tryit(label: string, f: any) { try { show(label, f()); } catch (e: any) { console.log(label + " -> throws " + e.constructor.name); } }
const a: Uint8Array = new Uint8Array([1, 2, 3, 4]);
const b: Int16Array = new Int16Array([1, 2, 3, 4]);
tryit("before.a.slice", () => a.slice(1, 3));
tryit("before.a.subarray", () => a.subarray(1, 3));
tryit("before.a.map", () => a.map((x) => x + 1));
tryit("before.a.filter", () => a.filter((x) => x > 2));
tryit("before.b.slice", () => b.slice(1, 3));
tryit("before.b.subarray", () => b.subarray(1, 3));
tryit("before.b.map", () => b.map((x) => x + 1));
tryit("before.b.filter", () => b.filter((x) => x > 2));
for (let k = 0; k < 2; k++) { const s = a.slice(k); console.log("before.loop " + s[Symbol.toStringTag] + " " + s.length); }
Object.defineProperty(Uint8Array.prototype, "constructor", { value: Float32Array, writable: true, configurable: true });
tryit("after.a.slice", () => a.slice(1, 3));
tryit("after.a.subarray", () => a.subarray(1, 3));
tryit("after.a.map", () => a.map((x) => x + 1));
tryit("after.a.filter", () => a.filter((x) => x > 2));
tryit("after.b.slice", () => b.slice(1, 3));
tryit("after.b.subarray", () => b.subarray(1, 3));
tryit("after.b.map", () => b.map((x) => x + 1));
tryit("after.b.filter", () => b.filter((x) => x > 2));
for (let k = 0; k < 2; k++) { const s = a.slice(k); console.log("after.loop " + s[Symbol.toStringTag] + " " + s.length); }
