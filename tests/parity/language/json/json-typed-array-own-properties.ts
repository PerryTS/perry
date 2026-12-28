// JSON.stringify of a typed array, Buffer, ArrayBuffer or DataView with properties of its own.
"use strict";
const S = (n: string, g: () => any) => { try { const v = g(); console.log(n, "|", typeof v === "string" ? v : String(v)); } catch (e: any) { console.log(n, "|", e.name + ": " + e.message); } };
const mk: Record<string, () => any> = { u8: () => new Uint8Array(2), f64: () => new Float64Array([1.5, 2]), i32: () => new Int32Array(2), big: () => new BigInt64Array(0), clamped: () => new Uint8ClampedArray(2), empty: () => new Uint8Array(0), ab: () => new ArrayBuffer(4), sab: () => new SharedArrayBuffer(4), dv: () => new DataView(new ArrayBuffer(4)), buf: () => Buffer.from([1, 2]) };
for (const [n, m] of Object.entries(mk)) {
  S(n + " json extra", () => { const t = m(); t.foo = 1; t.bar = { a: [1] }; t.u = undefined; t.f = () => 1; return JSON.stringify(t); });
  S(n + " json nested indent", () => { const t = m(); t.foo = "x"; return JSON.stringify({ t, k: [t] }, null, 1); });
  S(n + " json getter/hidden/symbol", () => { const t = m(); Object.defineProperty(t, "g", { enumerable: true, get() { return 7; } }); Object.defineProperty(t, "h", { value: 1 }); t[Symbol("s")] = 1; return JSON.stringify(t); });
  S(n + " json replacer fn", () => { const t = m(); t.foo = 1; const k: string[] = []; const r = JSON.stringify(t, (a, b) => { k.push(a); return b; }); return r + " " + k.join(); });
  S(n + " json replacer list", () => { const t = m(); t.foo = 1; return JSON.stringify(t, ["0", "foo"]); });
  S(n + " json toJSON", () => { const t = m(); t.toJSON = () => "J"; return JSON.stringify([t]); });
  S(n + " json deleted", () => { const t = m(); t.foo = 1; t.bar = 2; delete t.foo; return JSON.stringify(t) + Object.keys(t); });
}
