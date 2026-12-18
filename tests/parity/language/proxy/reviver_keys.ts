const sym = Symbol("skip");
const p = new Proxy({ a: 1, hidden: 2, b: 3, [sym]: 4 }, {
  ownKeys(t) { console.log("keys"); return ["b", sym, "hidden", "missing", "a"]; },
  getOwnPropertyDescriptor(t, k) {
    console.log("descriptor", String(k));
    if (k === "hidden") return { configurable: true, enumerable: false };
    return Reflect.getOwnPropertyDescriptor(t, k);
  },
  get(t, k, r) { console.log("get", String(k)); return Reflect.get(t, k, r); },
  defineProperty(t, k, d) { console.log("define", String(k)); return Reflect.defineProperty(t, k, d); },
  deleteProperty(t, k) { console.log("delete", String(k)); return Reflect.deleteProperty(t, k); },
});
JSON.parse("[0,1]", function (this: any, k, v) {
  if (k === "0") this[1] = p;
  console.log("reviver", k);
  return k === "b" ? undefined : v;
});
