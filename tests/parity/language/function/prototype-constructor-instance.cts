// `constructor` found on an instance's chain is the function that made the
// chain's prototype object (ECMA-262 10.2.5 step 6, 10.1.8.1).
function P(this: any, n: any) { this.n = n; }
const p: any = new (P as any)(1);
const q: any = new p.constructor('x');
console.log(typeof q.n, q.n + 1, q instanceof (P as any), p.n + 1);

let hits: any = 0;
function Q(n: any) { hits = 'S' + n; }
const o: any = Object.create(Object.create(Q.prototype));
new o.constructor(9);
console.log(typeof hits, hits + 1);

function Node2(this: any, v: any) { this.v = v; }
Node2.prototype.copy = function (this: any) { return new this.constructor('c' + this.v); };
const n2: any = new (Node2 as any)(5).copy();
console.log(typeof n2.v, n2.v + 1);

let made: any = 0;
function R(n: any) { made = 'R' + n; }
Object.defineProperty(R.prototype, 'x', { set(this: any, v: any) { new this.constructor(v); } });
const r: any = {};
Object.setPrototypeOf(r, R.prototype);
r.x = 9;
console.log(typeof made, made + 1);

function make() {
  let runs = 0;
  return function T(this: any, n: any) { runs += 1; this.n = n + runs; };
}
const T1: any = make(), T2: any = make();
const t: any = new (new T1(1).constructor)('t');
console.log(t.n, t instanceof T1, t instanceof T2, new T2.prototype.constructor(1).n);
