// A program that deletes or redefines an accessor global: the read after the
// change answers the change, the read before it the realm's object.
const before = performance;
console.log("before:", typeof before.now());
delete (globalThis as any).performance;
console.log("deleted:", "performance" in globalThis, typeof (globalThis as any).performance);
try {
  performance.now();
  console.log("read after delete: no throw");
} catch (e) {
  console.log("read after delete:", (e as Error).constructor.name);
}
Object.defineProperty(globalThis, "crypto", { value: { tag: "mine" }, configurable: true, writable: true });
console.log("crypto redefined:", (crypto as any).tag);
Object.defineProperty(globalThis, "performance", { get() { return { now: () => 42 }; }, configurable: true });
console.log("perf user getter:", performance.now());
