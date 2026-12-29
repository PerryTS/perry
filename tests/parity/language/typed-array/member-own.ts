// A typed-array method call whose receiver owns the key, inherits from another
// prototype or is another kind of object runs what the lookup finds.
const show = (n: string, f: () => any) => {
  try { const v = f(); console.log(n, ArrayBuffer.isView(v) ? v.constructor.name + ":" + Array.from(v as any).join() : String(v)); }
  catch (e: any) { console.log(n, "throws", e.name); }
};
const make = (): any => new Uint8Array([3, 1, 2]);
const pick = (...k: string[]) => k[process.argv.length % 1];
show("assigned", () => { const a = make(); a.set = () => "own set"; return a.set([9]); });
show("defined value", () => { const a = make(); Object.defineProperty(a, "subarray", { value: () => "own subarray" }); return a.subarray(1); });
show("defined getter", () => { const a = make(); Object.defineProperty(a, "fill", { get() { return () => "own fill"; } }); return a.fill(1); });
show("legacy getter", () => { const a = make(); a.__defineGetter__("sort", () => () => "own sort"); return a.sort(); });
show("computed key", () => { const a = make(); a[pick("copyWithin")] = () => "own copyWithin"; return a.copyWithin(0, 1); });
show("computed define", () => { const a = make(); Object.defineProperty(a, pick("slice"), { value: () => "own slice" }); return a.slice(1); });
show("assign named", () => { const a = make(); Object.assign(a, { set: () => "assigned set" }); return a.set([9]); });
show("assign unknown", () => { const a = make(); const src: any = {}; src[pick("subarray")] = () => "assigned subarray"; Object.assign(a, src); return a.subarray(1); });
show("assign parsed", () => { const a = make(); Object.assign(a, JSON.parse('{"fill":7}')); return a.fill(1); });
show("null member", () => { const a = make(); a.sort = undefined; return a.sort(); });
show("late own", () => { const a = make(); const r: any[] = []; for (let i = 0; i < 2; i++) { r.push(a.fill(i)); a.fill = () => "late fill"; } return r.map(String).join("|"); });
// The instance has another prototype.
show("relinked", () => { const a = make(); Object.setPrototypeOf(a, { set: () => "proto set" }); return a.set([9]); });
show("relinked __proto__", () => { const a = make(); a.__proto__ = { fill: () => "proto fill" }; return a.fill(9); });
show("relinked Reflect", () => { const a = make(); Reflect.setPrototypeOf(a, { sort: () => "proto sort" }); return a.sort(); });
function F() {}
F.prototype = { subarray: () => "given subarray", set: () => "given set" };
show("new target function", () => (Reflect.construct(Uint8Array, [2], F) as any).subarray(1));
class X extends Uint8Array { fill(): any { return "class fill"; } sort(): any { return "class sort"; } }
show("new target class", () => (Reflect.construct(Uint8Array, [2], X) as any).fill(1));
show("new target base", () => (Reflect.construct(X, [2], Uint8Array) as any).fill(1));
show("new target picked", () => (Reflect.construct(Uint8Array, [2], [F, X][process.argv.length % 1] as any) as any).set([1]));
show("new target bound", () => (Reflect.construct(Uint8Array, [2], F.bind(null)) as any).fill(5));
show("new target unknown", () => { const g: any = globalThis; g.taTarget = F; return (Reflect.construct(Uint8Array, [2], g[pick("taTarget")]) as any).set([1]); });
// Subclass, Proxy, mixtures, spread.
class S extends Uint8Array { set(): any { return "class set"; } }
show("subclass own", () => (new S(2) as any).set([1]));
show("subclass inherited", () => { const s = new S([1, 2, 3]); const t: any = s.subarray(1); return t.set([1]) + " " + t.constructor.name; });
show("proxy", () => (new Proxy(make(), { get: (t, k) => (k === "set" ? () => "trap set" : Reflect.get(t, k)) }) as any).set([1]));
for (const v of [[5, 4], make(), { fill: () => "object fill" }] as any[]) show("mixture", () => String(v.fill(1)));
show("spread", () => { const a = make(); const r: [number, number, number] = [7, 0, 2]; return a.fill(...r); });
show("spread set", () => { const a = make(); const r: any[] = [[8, 9], 1]; a.set(...r); return a; });
