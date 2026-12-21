import { Resolver } from "node:dns";
import { Resolver as PromiseResolver } from "node:dns/promises";

for (const C of [Resolver, PromiseResolver]) {
  const instance = new C();
  const p = C.prototype;
  console.log(instance instanceof C, Object.getPrototypeOf(instance) === p, p.constructor === C);
  console.log(Object.getOwnPropertyNames(p).sort().join(","));
  for (const key of Object.keys(p)) {
    const d = Object.getOwnPropertyDescriptor(p, key)!;
    console.log(key, d.value.name, d.value.length, d.writable, d.enumerable, d.configurable,
      !Object.hasOwn(instance, key), (instance as any)[key] === d.value);
  }
  try {
    p.resolve4.call(instance, 42, () => {});
  } catch (e: any) {
    console.log(e.name, e.code, e.message);
  }
}
try {
  Resolver.prototype.resolve.call(new Resolver(), "localhost", "INVALID", () => {});
} catch (e: any) {
  console.log(e.name, e.code, e.message);
}
