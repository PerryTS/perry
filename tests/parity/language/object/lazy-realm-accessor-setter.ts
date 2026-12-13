// node's `performance` setter replaces the value its getter answers; the bare
// read sees it, before and after the global object is touched as a value.
function readPerf(): any {
  return performance;
}
const original = readPerf();
console.log(typeof original.now);

// Assignment to the bare name runs the setter.
(performance as any) = { tag: "assigned" };
console.log(readPerf().tag, (performance as any).tag);

(globalThis as any).performance = { tag: "through-globalThis" };
console.log(readPerf().tag, typeof performance);

(performance as any) = original;
console.log(readPerf() === original, typeof performance.now());

const d = Object.getOwnPropertyDescriptor(globalThis, "performance")!;
console.log(typeof d.get, typeof d.set, d.enumerable, d.configurable);
d.set!.call(globalThis, 99);
console.log(readPerf());
