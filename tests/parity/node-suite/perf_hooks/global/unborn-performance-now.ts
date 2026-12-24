// R-PERF-NOW-UNBORN: `performance.now()` answers without the performance
// object's birth only while its read is the builtin `now`. Every written
// `now` (own, on the prototype, the global replaced) is what the call runs,
// patched after the first calls here.
const a = performance.now();
const b = performance.now();
console.log("number:", typeof a, "monotonic:", b >= a, "non-negative:", a >= 0);
function tick(): number {
  return performance.now();
}
console.log("site in a function:", typeof tick());

(performance as any).now = () => 1;
console.log("own now:", performance.now(), tick());
delete (performance as any).now;
console.log("own now deleted:", typeof performance.now(), performance.now() !== 1);

const proto = Object.getPrototypeOf(performance);
const saved = proto.now;
proto.now = function (this: unknown) {
  return this === performance ? 2 : -2;
};
console.log("prototype now:", performance.now(), tick());
proto.now = saved;
console.log("prototype restored:", performance.now() !== 2);

const p = performance;
console.log("alias:", typeof p.now(), p === performance);

(globalThis as any).performance = { now: () => 3 };
console.log("global set:", performance.now(), tick());
Object.defineProperty(globalThis, "performance", {
  configurable: true,
  get() {
    return { now: () => 4 };
  },
});
console.log("global redefined:", performance.now(), tick());
