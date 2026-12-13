// R-PERF-NOW-UNBORN: the `performance` global redefined before its first
// read: `performance.now()` reads the new value.
Object.defineProperty(globalThis, "performance", {
  configurable: true,
  writable: true,
  value: { now: () => 6 },
});
console.log("redefined before the first call:", performance.now());
(globalThis as any).performance = { now: () => 7 };
console.log("assigned:", performance.now());
