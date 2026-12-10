// A method call performs its Get and Call at any recursion depth (ECMA-262 13.3.6). The generic
// dispatcher once stopped at 512 nested calls and returned one shared empty object without reading
// or calling the method, so a deep fused call through a Proxy (or any receiver that reaches ...
class Box { v: any = 0; }
const seen = new Box();
let gets = 0;
let calls = 0;
const endA = { numberOrMarker: 17 };
const endB = { numberOrMarker: 23 };
function make(end: any): any {
  let self: any;
  self = new Proxy({ step(n: number): any {
    calls++;
    if (this !== self) return null;
    if (n === 0) return end;
    return self.step(n - 1);
  } }, { get(t: any, k: any, r: any) { gets++; return Reflect.get(t, k, r); } });
  return self;
}
const a = make(endA);
const b = make(endB);
const deepA = a.step(2000);
const deepB = b.step(2000);
seen.v = deepA.numberOrMarker;
console.log("a", deepA === endA, seen.v);
console.log("b", deepB === endB, deepB.numberOrMarker, deepA !== deepB);
console.log("counts", gets, calls);
