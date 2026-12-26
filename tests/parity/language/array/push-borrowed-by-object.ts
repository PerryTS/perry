// The built-in `push` on array-like objects that are declared as arrays, in a
// program that also gives an object `Array.prototype`: the element is appended to
// the object, wherever the variable lives, and the variable keeps naming it.
function indexed(n: number, target: any = {}): any {
  for (let i = 0; i < n; i++) target[i] = i;
  return target;
}
function show(name: string, a: number[], same: boolean, result: unknown): void {
  console.log(name, result, same, JSON.stringify(a), a.length);
}
let moduleValue: number[] = [];
function onParameter(a: number[]): void {
  const before: unknown = a;
  const result = a.push(7);
  show('parameter', a, a === before, result);
}
function onModule(o: any): void {
  moduleValue = o;
  const result = moduleValue.push(7);
  show('module', moduleValue, moduleValue === o, result);
}
function onCaptured(o: any): void {
  let a: number[] = o;
  const add = (v: number): number => a.push(v);
  add(6);
  const result = add(7);
  show('captured', a, a === o, result);
}
class Fields {
  length = 0;
  push = Array.prototype.push as any;
}
const makers: (() => any)[] = [
  () => {
    const o = indexed(4);
    o.length = 4;
    o.push = Array.prototype.push;
    return o;
  },
  () => {
    const o = indexed(4);
    o.push = Array.prototype.push;
    return o;
  },
  () => indexed(4, []),
  () => Object.setPrototypeOf(indexed(4), Array.prototype),
  () => new Fields(),
];
for (const make of makers) {
  onParameter(make());
  onModule(make());
  onCaptured(make());
}
