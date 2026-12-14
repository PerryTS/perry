// R-UNBORN-PROTO-MISS: Proxy receivers take the trap or the target path.
const target: any = { a: 1 };
const p1: any = new Proxy(target, {});
const p2: any = new Proxy(target, { get: (t, k) => (k === "allowNegative" ? "trap" : Reflect.get(t, k)) });
const r = [p1.allowNegative, p1.a, p2.allowNegative, p2.a, typeof p1.toString, "toString" in p1];
console.log(r.map(String).join(","));
