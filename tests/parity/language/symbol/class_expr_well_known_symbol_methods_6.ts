// Regression tests: well-known-symbol methods on class *expressions*.
var gm1: any, gm2: any;
var oV: any;
oV = class oV {
  iterator: any;
  constructor(q: any) { this.iterator = q; }
  [(gm1 = new WeakMap(), Symbol.asyncIterator)]() { return this.iterator(); }
};
const S: any = class {
  [(gm2 = 1, Symbol.iterator)]() {
    let d = false;
    return { next: () => d ? { done: true, value: 0 } : (d = true, { done: false, value: 5 }) };
  }
};
async function* mk() { yield "x"; yield "y"; }
(async () => {
  const evs: any[] = [];
  for await (const e of new oV(mk)) evs.push(e);
  console.log("comma-async:", evs.join(","));
  console.log("comma-sync:", [...new S()].join(","));
  console.log("side effects:", gm1 instanceof WeakMap, gm2);
})();
