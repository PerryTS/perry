// R-INLINE-FRAMES: an index-specialized method body ($idx_u31) whose every
// call is inlined is deleted; the chain of the calls inlined with it names
// the method, which the link keeps, not the deleted body.
// The index setter on Array.prototype makes the element store a call that can
// record frames. It stores as a plain store would, so the output is the same
// where the definition is refused (a compiled program's built-ins are closed
// to index keys).
class Holder {
  vals: any[];
  constructor(v: any[]) {
    this.vals = v;
  }
  put(i: number, v: any): void {
    this.vals[i] = v;
  }
}
function run(): string {
  try {
    Object.defineProperty(Array.prototype, "1", {
      set(v) {
        Object.defineProperty(this, "1", { value: v, writable: true, enumerable: true, configurable: true });
      },
      configurable: true,
    });
  } catch (e) {}
  const b: any[] = [1, 2, 3];
  new Holder(b).put(1, "own");
  const c: any[] = [1, , 3];
  new Holder(c).put(1, "z");
  delete (Array.prototype as any)[1];
  return JSON.stringify(b) + " " + JSON.stringify(c) + " " + (1 in c) + " " + c.length;
}
console.log(run());
