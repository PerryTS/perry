const a = new Uint8Array(4);
let n = 0;
Object.defineProperty(Uint8Array.prototype, "foo", {
  set(this: Uint8Array, v: number) { if (this === a) n += v; }
});
(a as any).foo = 2;
const key: any = "foo";
a[key] = 3;
Object.preventExtensions(a);
console.log(Reflect.set(a, "foo", 4), n, Object.hasOwn(a, "foo"));
