// Symbol keys stay in the map and out of the for-in; integer names come first;
// "__proto__", static members, private names.
const sym = Symbol("own");
class P {
  #priv = 1;
  static st() { return "st"; }
  static get sg() { return "sg"; }
  get z() { return "z"; }
  get 2() { return "two"; }
  get 1() { return "one"; }
  get [Symbol.toStringTag]() { return "Tag"; }
  [Symbol.iterator]() { return [1][Symbol.iterator](); }
  get a() { return this.#priv; }
}
class Q { get [sym]() { return "sym"; } get q() { return "q"; } }
class R { get ["__proto__"]() { return "own proto"; } get r() { return "r"; } }
function show(name: string, o: any) {
  const ds: any = Object.getOwnPropertyDescriptors(o);
  const keys: string[] = [];
  for (const key in ds) keys.push(key);
  console.log(name, "for-in", keys.join());
  console.log(name, "keys", Object.keys(ds).join());
  console.log(name, "ownKeys", Reflect.ownKeys(ds).map(String).join());
  console.log(name, "symbols", Object.getOwnPropertySymbols(ds).map(String).join());
  return ds;
}
const p = show("P", P.prototype);
console.log(p[Symbol.toStringTag].get.call(null), typeof p[Symbol.iterator].value, p[2].get(), p["1"].get());
const q = show("Q", Q.prototype);
console.log(q[sym].get.call(null), "enumerable" in q[sym]);
const r = show("R", R.prototype);
console.log(Object.hasOwn(r, "__proto__"), Object.getPrototypeOf(r) === Object.prototype);
const s = show("static", P);
console.log(s.st.value(), s.sg.get(), s.z);
class T { }
for (const key in p) if (p[key].get) Object.defineProperty(T.prototype, key, p[key]);
const t: any = new T();
console.log(t[1], t[2], t.z, String(t));
try { console.log(t.a); } catch (e) { console.log((e as Error).constructor.name); }
for (const k of Reflect.ownKeys(p)) Object.defineProperty(T.prototype, k, { ...p[k], configurable: true });
console.log(String(new T()), [...(new T() as any)].join());
