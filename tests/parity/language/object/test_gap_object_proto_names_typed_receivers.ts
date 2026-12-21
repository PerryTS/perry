// statically typed receivers, overrides that write a proven field
class P { x = 1; y = 2; sum() { return this.x + this.y; } }
const p = new P(); const st = { hits: 0, last: "none" };
(Error.prototype as any).hasOwnProperty = function (k: any) { p.x = "X" as any; st.hits = 0.5; st.last = k; return true; };
(Error.prototype as any).valueOf = function (this: any) { (p as any).y = null; st.hits = this.message; return this; };
(TypeError.prototype as any).isPrototypeOf = function () { p.x = 40; (st as any).last = 3; return true; };
function viaError(e: Error) { const a = p.x; const r = e.hasOwnProperty("q"); console.log(a, p.x, r, st.hits, st.last, p.sum()); const b = p.y; const v = e.valueOf(); console.log(b, p.y, v === e, st.hits, p.sum()); }
viaError(new Error("m")); p.x = 1; p.y = 2; st.hits = 0; viaError(new TypeError("t"));
function viaType(e: TypeError) { const r = e.isPrototypeOf(p); console.log(r, p.x, st.last, p.sum()); }
viaType(new TypeError("z")); try { null!.x; } catch (e: any) { console.log(e.hasOwnProperty("w"), p.x, e.isPrototypeOf({}), p.x); }
class MyErr extends Error { hasOwnProperty(k: any): boolean { p.y = "sub" as any; return super.hasOwnProperty(k); } } p.y = 2; console.log(new MyErr("a").hasOwnProperty("b"), p.y, st.last);
(Promise.prototype as any).valueOf = function () { p.y = [1] as any; return 7; }; const q: Promise<number> = Promise.resolve(1); p.y = 2; console.log(q.valueOf() as any, p.y, p.sum());
const f: Float64Array = new Float64Array([1, 2]); Object.setPrototypeOf(Object.getPrototypeOf(Float64Array.prototype), { valueOf() { p.y = { z: 1 } as any; return 8; }, propertyIsEnumerable(k: any) { st.hits = k; return k; } });
p.y = 2; console.log(f.valueOf() as any, typeof p.y, f.propertyIsEnumerable("e"), st.hits, f.fill(3)[1], f.map((x) => x + 1).join());
