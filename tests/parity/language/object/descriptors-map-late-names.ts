// A name added to the source after the call is not in the map; one added before
// the next call is.
class P { get a() { return "a"; } }
const maps: any[] = [];
const names = ["b", "c"];
for (let i = 0; i < 3; i++) {
  const ds: any = Object.getOwnPropertyDescriptors(P.prototype);
  maps.push(ds);
  const keys: string[] = [];
  for (const key in ds) keys.push(key);
  console.log(i, keys.join(), typeof ds.b, typeof ds.c, "b" in ds, Object.hasOwn(ds, "c"));
  if (i === 0) Object.defineProperty(P.prototype, "b", { get() { return "late b"; }, configurable: true, enumerable: false });
  if (i === 1) (P.prototype as any).c = "late c";
}
for (const ds of maps) {
  class T { }
  for (const key in ds) if (key !== "constructor") Object.defineProperty(T.prototype, key, ds[key]);
  const t: any = new T();
  console.log(t.a, t.b, t.c);
}
const before: any = Object.getOwnPropertyDescriptors(P.prototype);
Object.defineProperty(P.prototype, "b", { get() { return "replaced"; } });
console.log(before.b.get(), (new P() as any).b);
console.log(names.length, Object.values(before).length, Object.entries(before).map((e: any) => e[0]).join());
console.log(Object.keys(Object.create({}, before)).length, (Object.create({}, before) as any).a);
const made: any = Object.defineProperties({}, Object.getOwnPropertyDescriptors(P.prototype));
console.log(made.a, made.b, made.c, Object.keys(made).join());
const spread: any = { ...before };
console.log(Object.keys(spread).join(), spread.a.get(), spread.c.value);
