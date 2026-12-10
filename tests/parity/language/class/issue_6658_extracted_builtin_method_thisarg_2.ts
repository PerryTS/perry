// Regression tests for #6658 (pi wall #7): an extracted builtin method used as a callback with an
// explicit `thisArg` — `arr.forEach(set.add, set)` — must invoke the builtin with `this = thisArg`,
// exactly as node does.
function thrown(fn: () => void): string {
  try {
    fn();
    return "NO_THROW";
  } catch (e: any) {
    return e.constructor.name + ": " + e.message;
  }
}
const SRC: any = { A: ["x"] };
const KEYS = ["A"];
const dyn = SRC[KEYS[0]];
const t4: any = new Set();
const m: any = new Map();
console.log("undef:", thrown(() => dyn.forEach(t4.add)));
console.log("obj:", thrown(() => dyn.forEach(t4.add, {})));
console.log("cross:", thrown(() => dyn.forEach(m.set, t4)));
console.log("num:", thrown(() => dyn.forEach(t4.add, 5.5 as any)));
console.log("str:", thrown(() => dyn.forEach(t4.add, "abc" as any)));
console.log("null:", thrown(() => (Set.prototype.add as any).call(null, 1)));
class Foo {}
console.log("inst:", thrown(() => (Set.prototype.add as any).call(new Foo(), 1)));
console.log("arr:", thrown(() => (Set.prototype.add as any).call([1, 2], 1)));
