// An object whose state no clone carries is refused by its name.
import v8 from "node:v8";
const refusal = (name: string, value: any) => {
  try { v8.serialize(value); console.log(name, "written"); } catch (e: any) { console.log(name, e.name + ": " + e.message); }
};
refusal("proxy of an array", new Proxy([1, 2], {}));
refusal("proxy inside", { a: [new Proxy([1], {})] });
refusal("weakref", new WeakRef({}));
refusal("registry", new FinalizationRegistry(() => {}));
refusal("map iterator", new Map([[1, 2]]).entries());
refusal("set iterator", new Set([1]).values());
refusal("array iterator", [1].values());
refusal("buffer iterator", Buffer.from([1]).values());
refusal("search params iterator", new URLSearchParams("a=1").entries());
refusal("string iterator", "a"[Symbol.iterator]());
refusal("match iterator", "a".matchAll(/a/g));
refusal("iterator helper", [1].values().map((x) => x));
const revoked = Proxy.revocable([1], {});
revoked.revoke();
refusal("revoked proxy", revoked.proxy);
let later = 0;
const list: any = [1];
list.f = () => 1;
Object.defineProperty(list, "g", { get() { later++; return 1; }, enumerable: true });
refusal("before a getter", list);
console.log("getters after the refusal", later);
