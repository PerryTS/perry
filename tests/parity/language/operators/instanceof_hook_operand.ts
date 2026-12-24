// `v instanceof C` hands the `Symbol.hasInstance` method `v` itself: a Proxy
// arrives as the Proxy, not as its target. Without a method, a Proxy is an
// instance through its target's prototype chain.
const seen: string[] = [];
const target: any = {};
const proxy: any = new Proxy(target, {});
const name = (v: any): string => (v === proxy ? "proxy" : v === target ? "target" : "other");

// First, while nothing has used Uint8Array yet: the method is inherited.
const TypedArray: any = Object.getPrototypeOf(Uint8Array);
Object.defineProperty(TypedArray, Symbol.hasInstance, {
  configurable: true,
  value(v: any) { seen.push("inherited " + name(v)); return v === proxy; },
});
console.log(proxy instanceof Uint8Array, target instanceof Uint8Array, seen.join());
delete TypedArray[Symbol.hasInstance];
seen.length = 0;

const own: any = function () {};
Object.defineProperty(own, Symbol.hasInstance, {
  value(v: any) { seen.push("own " + name(v)); return v === proxy; },
});
console.log(proxy instanceof own, target instanceof own, seen.join());

class Plain {}
const plain: any = new Proxy(new Plain(), {});
console.log(plain instanceof Plain, plain instanceof Object, proxy instanceof Plain, new Proxy(plain, {}) instanceof Plain);
console.log(new Proxy([], {}) instanceof Array, new Proxy(new Uint8Array(1), {}) instanceof Uint8Array, new Proxy(new Map(), {}) instanceof Map);
