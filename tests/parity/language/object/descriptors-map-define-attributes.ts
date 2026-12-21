// The definition keeps the descriptor's attributes and kind, and throws on a
// non-configurable or frozen target.
class P {
  get a() { return 1; }
  set s(v: number) { }
  m() { return "m"; }
}
(P.prototype as any).plain = 5;
Object.defineProperty(P.prototype, "hidden", { value: 6, enumerable: false, writable: false, configurable: false });
Object.defineProperty(P.prototype, "shown", { get() { return 7; }, enumerable: true, configurable: false });
const copyTo = (target: any) => {
  const ds: any = Object.getOwnPropertyDescriptors(P.prototype);
  for (const key in ds) {
    if (key === "constructor") continue;
    try { Object.defineProperty(target, key, ds[key]); } catch (e) { console.log(key, (e as Error).constructor.name); }
  }
};
class T { }
copyTo(T.prototype);
for (const k of Object.getOwnPropertyNames(T.prototype).sort()) {
  const d: any = Object.getOwnPropertyDescriptor(T.prototype, k);
  console.log(k, "get" in d, typeof d.get, typeof d.set, "value" in d, typeof d.value, d.writable, d.enumerable, d.configurable);
}
const t: any = new T();
console.log(t.a, t.m(), t.plain, t.hidden, t.shown, t.s);
for (const k in t) console.log("in", k);
t.m = () => "own";
console.log(t.m());
try { "use strict"; t.hidden = 1; } catch (e) { console.log((e as Error).constructor.name); }
class F { }
Object.freeze(F.prototype);
copyTo(F.prototype);
console.log(Object.getOwnPropertyNames(F.prototype).join(), (new F() as any).a);
class L { }
Object.defineProperty(L.prototype, "a", { value: "locked", configurable: false });
copyTo(L.prototype);
console.log((new L() as any).a, (new L() as any).plain);
