// The replacement is another builtin: the call must run THAT builtin.
const TA: any = Object.getPrototypeOf(Uint8Array.prototype);
const out = (n: string, f: () => any) => { try { const v = f(); console.log(n, ArrayBuffer.isView(v) ? Array.from(v as any).join() : String(v)); } catch (e: any) { console.log(n, "throws", e.name); } };
const u: any = new Uint8Array([3, 1, 2]);
const f: any = new Float64Array([3, 1, 2]);
TA.at = TA.indexOf;
out("u at=indexOf", () => u.at(1));
out("f at=indexOf", () => f.at(1));
(Float64Array.prototype as any).slice = Array.prototype.slice;
out("f slice=Array slice", () => Array.isArray(f.slice(1)));
(Uint8Array.prototype as any).reverse = TA.sort;
out("u reverse=sort", () => u.reverse());
const w: any = new Int16Array([1, 2, 3]);
Object.setPrototypeOf(Int16Array.prototype, Array.prototype);
out("w relinked push", () => w.push);
out("w relinked map", () => Array.isArray(w.map((x: any) => x)));
out("w relinked fill", () => w.fill(9));
out("w relinked subarray", () => w.subarray(1));
