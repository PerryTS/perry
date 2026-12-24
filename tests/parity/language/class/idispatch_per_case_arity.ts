// Regression test for #5437 (Next.js `f.get(r, u, context)` wall): the inline method-dispatch tower
// (`idispatch`) used a SINGLE arg-bundling decision for ALL candidate implementors of a method
// name. When at least one implementor had a `...rest` param, every case — including non-rest ...
class WithRest {
  get(...r: any[]): string { return "rest:" + r.length; }
}
class ThreeArg {
  get(a: any, b: any, c: any): string {
    return "three:" + String(a) + "," + String(b) + "," + String(c);
  }
}
class OneArg {
  get(a: any): string { return "one:" + String(a); }
}

function pick(n: number): any {
  if (n === 0) return new WithRest();
  if (n === 1) return new ThreeArg();
  return new OneArg();
}

const r0: any = pick(0);
const r1: any = pick(1);
const r2: any = pick(2);
console.log(r0.get(10, 20, 30));
console.log(r1.get(10, 20, 30));
console.log(r2.get(10, 20, 30));
