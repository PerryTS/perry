import { AsyncLocalStorage, AsyncResource } from "node:async_hooks";

// A Proxy around a function is a callable: bind() reads its name and length
// through the `get` trap and calls it through the `apply` trap.
const reads: string[] = [];
const add: any = new Proxy(
  function add(a: number, b: number) {
    return a + b;
  },
  {
    get(target: any, key) {
      reads.push(String(key));
      return target[key];
    },
    apply(target, receiver, args) {
      return Reflect.apply(target, receiver, args) * 10;
    },
  },
);
const bound: any = AsyncResource.bind(add);
console.log(typeof bound, bound.length, bound(1, 2));
console.log(reads.includes("name"), reads.includes("length"));
const resource = new AsyncResource("R");
console.log((resource.bind(add) as any)(2, 3), resource.runInAsyncScope(add, null, 4, 5));
const storage = new AsyncLocalStorage<number>();
const inside: any = new Proxy(() => storage.getStore(), {});
console.log(storage.run(7, () => AsyncLocalStorage.bind(inside))(), storage.run(8, inside));
console.log(AsyncLocalStorage.snapshot()(add, 1, 1));
const plain: any = new Proxy((a: number, b: number) => a + b, {});
console.log((AsyncResource.bind(plain) as any)(1, 2));
