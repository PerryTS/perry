// The prototype object of a function holds the function as its `constructor`
// (ECMA-262 10.2.5 MakeConstructor step 6): a call through it runs the body.
let a: any = 0, b: any = 0, c: any = 0, d: any = 0, e: any = 0, f: any = 0, g: any = 0;
function A(n: any) { a = 'S' + n; }
function B(n: any) { b = 'S' + n; }
function C(n: any) { c = 'S' + n; }
function D(n: any) { d = 'S' + n; }
function E(n: any) { e = 'S' + n; }
const F: any = function (n: any) { f = 'S' + n; };
function G(this: any, n: any) { g = 'S' + n; this.n = n; }
new (A as any).prototype.constructor(9);
console.log(typeof a, a + 1);
B.prototype.constructor(9);
console.log(typeof b, b + 1);
const key = ['constr', 'uctor'].join('');
new (C as any).prototype[key](...[9]);
console.log(typeof c, c + 1);
const { constructor: K } = D.prototype;
Reflect.construct(K, [9]);
console.log(typeof d, d + 1);
E.prototype.constructor.call(null, 9);
console.log(typeof e, e + 1);
Object.getOwnPropertyDescriptor(F.prototype, 'constructor')!.value(9);
console.log(typeof f, f + 1);
class H extends (G as any).prototype.constructor { constructor() { super(4); } }
const h: any = new H();
console.log(typeof g, g + 1, typeof h.n, h.n + 1);
