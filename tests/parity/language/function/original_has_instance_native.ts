// The original `Symbol.hasInstance` asked by hooks on subclasses of native
// constructors, on bound functions and on proxies, and constructors whose
// `prototype` is missing or no object.
import { Writable, Duplex, PassThrough } from "node:stream";
import { EventEmitter } from "node:events";
const original: any = (Function.prototype as any)[Symbol.hasInstance];
let calls = 0;
function show(name: string, f: () => unknown): void {
  calls = 0;
  try {
    console.log(name, f(), calls);
  } catch (e: any) {
    console.log(name, e.name, calls);
  }
}
function count(): void {
  if (++calls > 5) throw new Error("recursion");
}

const natives: [string, any, () => unknown][] = [
  ["Writable", Writable, () => new Writable({ write() {} })],
  ["EE", EventEmitter, () => new EventEmitter()],
  ["Map", Map, () => new Map()],
  ["Array", Array, () => []],
  ["Uint8Array", Uint8Array, () => new Uint8Array(1)],
  ["Date", Date, () => new Date(0)],
  ["Error", Error, () => new TypeError("x")],
  ["Promise", Promise, () => Promise.resolve()],
  ["Buffer", Buffer, () => Buffer.from("a")],
];
for (const [name, Native, make] of natives) {
  class Sub extends Native {
    static [Symbol.hasInstance](v: any) {
      count();
      return v === 1 || original.call(this, v) || original.call(Native, v);
    }
  }
  const S: any = Sub;
  show(name + " sub", () => [(make() as any) instanceof S, (1 as any) instanceof S, {} instanceof S].join());
  show(name + " orig", () =>
    [original.call(Native, make()), original.call(Native, {}), original.call(Native, 5), original.call(S, make())].join());
}

const F: any = function () {};
const G: any = F.bind(null);
F[Symbol.hasInstance];
Object.defineProperty(F, Symbol.hasInstance, {
  value(v: any) {
    count();
    return v === 2 || original.call(this, v);
  },
});
show("bound", () => [new F() instanceof G, (2 as any) instanceof G, original.call(G, 2), original.call(F, 2)].join());
show("proxy", () => {
  const p: any = new Proxy(F, {});
  return [new F() instanceof p, original.call(p, new F()), original.call(p, 2)].join();
});
show("no prototype", () => {
  const arrow: any = () => 1;
  return original.call(arrow, {});
});
show("null proto", () => {
  const q: any = function () {};
  q.prototype = 3;
  return original.call(q, {});
});
show("arrow prim", () => original.call(() => 1, 5));
show("noncallable", () => [original.call({}, {}), original.call(undefined, {}), original.call(5, 5)].join());
show("getter hook", () => {
  const h: any = function () {};
  Object.defineProperty(h, Symbol.hasInstance, {
    get() {
      calls++;
      return undefined;
    },
  });
  return [new h() instanceof h, original.call(h, new h())].join();
});
show("inherits", () => {
  class A {
    static [Symbol.hasInstance](v: any) {
      calls++;
      return original.call(this, v);
    }
  }
  class B extends A {}
  const f: any = Object.setPrototypeOf(function () {}, A);
  return [
    new B() instanceof A, new B() instanceof B, new A() instanceof B, new f() instanceof f, {} instanceof f,
  ].join();
});
console.log(new PassThrough() instanceof Duplex, new Duplex({ read() {}, write() {} }) instanceof Writable);
