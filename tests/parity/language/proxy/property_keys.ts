const record = (trap: string, key: PropertyKey) => {
  console.log(trap, typeof key, String(key));
  return true;
};
const p = new Proxy({} as any, {
  has(t, k) { return record("has", k); },
  get(t, k) { return record("get", k); },
  set(t, k, v) { return record("set", k); },
  deleteProperty(t, k) { return record("delete", k); },
  defineProperty(t, k, d) { return record("define", k); },
  getOwnPropertyDescriptor(t, k) { record("descriptor", k); return undefined; },
});
console.log(3 in p, -0 in p, 1.5 in p);
const symbol = Symbol("key");
const key = { [Symbol.toPrimitive](hint: string) { console.log(hint); return symbol; } };
console.log((key as any) in p);
for (const k of [3, -0, symbol]) {
  console.log(k in p, p[k]);
  p[k] = 1;
  delete p[k];
  Object.defineProperty(p, k, { configurable: true });
  Object.getOwnPropertyDescriptor(p, k);
  Reflect.has(p, k);
  Reflect.get(p, k);
  Reflect.set(p, k, 1);
  Reflect.deleteProperty(p, k);
  Reflect.defineProperty(p, k, { configurable: true });
  Reflect.getOwnPropertyDescriptor(p, k);
}
