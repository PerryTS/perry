// `Reflect.construct` of a class made in a function runs the class of that call.
function make(n: number) {
  class C { v = n; args: any[]; constructor(...args: any[]) { this.args = args; } get() { return n; } static s = n; }
  return Reflect.construct(C, []) as any;
}
const a = make(1), b = make(2);
console.log(a.v, b.v, a.get(), b.get(), a.constructor.s, b.constructor.s, a.constructor === b.constructor);
function sub(n: number) {
  class P { p = n; }
  class C extends P { v = n + 1; constructor(x: any, y: any) { super(); (this as any).sum = x + y; } }
  const one = Reflect.construct(C, [n, 10]) as any, args = [n, 20], two = Reflect.construct(C, args as any) as any, three = Reflect.construct(C, [n, ...[30]] as any, P) as any;
  return [one.p, one.v, one.sum, two.sum, three.sum, three instanceof C, one instanceof C, Object.getPrototypeOf(three) === P.prototype].join();
}
console.log(sub(1), sub(2));
const inLoop = [];
for (const n of [3, 4]) { class L { v = n; } inLoop.push((Reflect.construct(L, []) as any).v); }
console.log(inLoop.join());
class Plain { x: any; constructor(x: any) { this.x = x; } }
console.log((Reflect.construct(Plain, ["x"]) as any).x, Reflect.construct(Plain, [1]) instanceof Plain);
try { Reflect.construct(Plain, 1 as any); } catch (e: any) { console.log(e.name); }
