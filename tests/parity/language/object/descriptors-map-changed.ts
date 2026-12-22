// A descriptors map changed before or during the loop.
class P { get a() { return "a"; } get b() { return "b"; } m() { return "m"; } }
function install(ds: any): any {
  class T { }
  const keys: string[] = [];
  for (const key in ds) { keys.push(key); if (key !== "constructor") Object.defineProperty(T.prototype, key, ds[key]); }
  const t: any = new T();
  console.log(keys.join(), t.a, t.b, t.c, t.d, typeof t.m);
  return t;
}
install(Object.getOwnPropertyDescriptors(P.prototype));
const added: any = Object.getOwnPropertyDescriptors(P.prototype);
added.c = { get() { return "c"; }, configurable: true };
install(added);
const assigned: any = Object.getOwnPropertyDescriptors(P.prototype);
Object.assign(assigned, { d: { get() { return "d"; } }, a: { value: "a2" } });
install(assigned);
const gone: any = Object.getOwnPropertyDescriptors(P.prototype);
delete gone.b;
install(gone);
const computed: any = Object.getOwnPropertyDescriptors(P.prototype);
computed[["c", "x"].slice(0, 1).join("")] = { get() { return "computed"; } };
install(computed);
const swapped: any = Object.getOwnPropertyDescriptors(P.prototype);
[swapped.a, swapped.b] = [swapped.b, swapped.a];
install(swapped);
const during: any = Object.getOwnPropertyDescriptors(P.prototype);
class T { }
for (const key in during) {
  if (key === "a") { delete during.m; during.b = { get() { return "during"; } }; }
  if (during[key].get) Object.defineProperty(T.prototype, key, during[key]);
}
const t: any = new T();
console.log(t.a, t.b, t.m);
const patched: any = Object.getOwnPropertyDescriptors(P.prototype);
patched.a.get = () => "patched";
patched.b.enumerable = true;
const u = install(patched);
for (const k in u) console.log("in", k);
