// Stores and definitions on typed arrays, ArrayBuffers and DataViews that cannot be extended.
"use strict";
const S = (n: string, g: () => any) => { try { const v = g(); console.log(n, "|", typeof v === "string" ? v : String(v)); } catch (e: any) { console.log(n, "|", e.name + ": " + e.message); } };
const mk: Record<string, () => any> = { u8: () => new Uint8Array(2), f64: () => new Float64Array([1.5, 2]), i32: () => new Int32Array(2), big: () => new BigInt64Array(0), clamped: () => new Uint8ClampedArray(2), empty: () => new Uint8Array(0), ab: () => new ArrayBuffer(4), sab: () => new SharedArrayBuffer(4), dv: () => new DataView(new ArrayBuffer(4)), buf: () => Buffer.from([1, 2]) };
for (const [n, m] of Object.entries(mk)) {
  S(n + " sealed new index", () => { const t = m(); Object.seal(t); t[50] = 1; return "no throw " + t[50]; });
  S(n + " preventExt index", () => { const t = m(); Object.preventExtensions(t); t[1] = 1; return "no throw " + t[1]; });
  S(n + " preventExt name", () => { const t = m(); Object.preventExtensions(t); t.foo = 1; return "no throw " + t.foo; });
  S(n + " preventExt dyn", () => { const t = m(); Object.preventExtensions(t); const k = ["foo", "x"][t.length === 77 ? 1 : 0]; t[k] = 1; return "no throw " + t.foo; });
  S(n + " preventExt sym", () => { const t = m(); Object.preventExtensions(t); const k = Symbol("q"); t[k] = 1; return "no throw " + t[k]; });
  S(n + " preventExt define", () => { const t = m(); Object.preventExtensions(t); Object.defineProperty(t, "foo", { value: 1 }); return "no throw " + t.foo; });
  S(n + " preventExt define sym", () => { const t = m(); Object.preventExtensions(t); Object.defineProperty(t, Symbol.for("z"), { value: 1 }); return "no throw"; });
  S(n + " preventExt define idx", () => { const t = m(); Object.preventExtensions(t); Object.defineProperty(t, "9", { value: 1, writable: true, enumerable: true, configurable: true }); return "no throw"; });
  S(n + " preventExt accessor", () => { const t = m(); Object.preventExtensions(t); Object.defineProperty(t, "foo", { get: () => 1 }); return "no throw " + t.foo; });
  S(n + " Reflect.define", () => { const t = m(); Object.preventExtensions(t); return Reflect.defineProperty(t, "foo", { value: 1 }) + " " + Reflect.set(t, "foo", 1) + " " + ("foo" in t); });
  S(n + " redefine ok", () => { const t = m(); t.foo = 1; Object.preventExtensions(t); Object.defineProperty(t, "foo", { value: 2 }); return t.foo; });
  S(n + " defineProperties", () => { const t = m(); Object.preventExtensions(t); Object.defineProperties(t, { a: { value: 1 } }); return "no throw"; });
  if (n !== "buf") S(n + " frozen index", () => { const t = m(); Object.freeze(t); t[0] = 1; return "no throw"; });
}
const fixed = new ArrayBuffer(4);
Object.freeze(fixed);
S("static index", () => { (fixed as any)[0] = 1; return "no throw"; });
const view = new DataView(new ArrayBuffer(4));
Object.preventExtensions(view);
S("static name", () => { (view as any).foo = 1; return "no throw"; });
S("static loop", () => { for (let i = 0; i < 2; i++) (view as any)[i] = i; return "no throw"; });
