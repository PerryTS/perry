// An own Symbol.iterator of a Map or a Set is read, checked and called as the
// one of any object: undefined and null are no method, a value that cannot be
// called and a result that is no object are errors, and both a getter and the
// method run with the collection as this.
//
// The program assigns no Symbol.iterator to a collection: such a write alone
// sends every loop through the general lookup.
const define = (target: any, descriptor: PropertyDescriptor): any =>
  Object.defineProperty(target, Symbol.iterator, descriptor);
const visit = (source: any): string => {
  const out: unknown[] = [];
  for (const item of source) out.push(item);
  return out.join();
};
const receivers: unknown[] = [];
const recorded = {
  get(this: unknown) {
    receivers.push(this);
    return function* (this: unknown) {
      receivers.push(this);
      yield "own";
    };
  },
};
for (const make of [() => new Map([[1, 2]]), () => new Set([1])]) {
  for (const value of [undefined, null, 1, () => 1]) {
    try {
      console.log(String(value), visit(define(make(), { value })));
    } catch (e) {
      console.log(String(value), e instanceof TypeError);
    }
  }
  const collection = define(make(), recorded);
  console.log(visit(collection), receivers.splice(0).map((r) => r === collection).join());
}
