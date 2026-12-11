// A redefinition of an accessor global is observed by the next read of the
// bare name: a data property, another accessor (with the global as `this`),
// and a delete (typeof undefined, a ReferenceError for the read).
function readPerf(): any {
  return performance;
}
const original = readPerf();
console.log(typeof original.now);

Object.defineProperty(globalThis, "performance", { value: 7, writable: true, configurable: true });
console.log(readPerf(), typeof performance);
(globalThis as any).performance = 8;
console.log(readPerf());

let calls = 0;
Object.defineProperty(globalThis, "performance", {
  get() {
    calls++;
    return this === globalThis ? "this-is-global" : "wrong-this";
  },
  configurable: true,
});
console.log(readPerf(), performance, calls);

Object.defineProperty(globalThis, "navigator", { get: () => "nav-redefined", configurable: true });
console.log(navigator, typeof navigator);

delete (globalThis as any).performance;
console.log(typeof performance);
try {
  console.log(readPerf());
} catch (e: any) {
  console.log(e instanceof ReferenceError, e.constructor.name);
}

Object.defineProperty(globalThis, "performance", { value: original, writable: true, configurable: true });
console.log(readPerf() === original, typeof performance.now());

for (let i = 0; i < 3; i++) {
  Object.defineProperty(globalThis, "crypto", { value: i, configurable: true });
  console.log(crypto);
}
