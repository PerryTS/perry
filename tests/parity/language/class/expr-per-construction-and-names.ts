// An instance field's class expression is another class per construction
// (15.7.10, 15.7.14); NamedEvaluation names one value, nothing inside it (8.4.5).
let n: any = 0;
class A {
  f: any = class { static ["a" + n++]: any = 1; };
  #g: any = class N { static me(): any { return N; } };
  k: any = 5;
  h: any = [class {}, this.k];
  g(): any { return this.#g; }
}
console.log(n);
const a: any = new A(), b: any = new A();
console.log(Object.keys(a.f).join(), Object.keys(b.f).join(), n, a.f === b.f, a.f.name);
console.log(a.g() === b.g(), a.g().me() === a.g(), b.g().me() === b.g(), a.g().name);
console.log(a.h[0] === b.h[0], a.h[1]);

const c1: any = () => class {}, c2: any = () => () => 1, c3: any = function () { return () => 2; };
const o: any = { p: () => class { static z: any = () => 1; } };
const [d = () => () => 3]: any = [];
console.log([c1, c1(), c2, c2(), c3, c3(), o.p, o.p(), o.p().z, d, d()].map((f) => f.name).join("|"));

// A parameter's default is named by the parameter.
function defaults(p: any = class {}, q: any = () => () => 1, r: any = function own() {}, [s]: any = [class {}]): any {
  return [p, q, q(), r, s].map((f) => f.name).join("|");
}
const arrow: any = (p: any = class { static k: any = 1; }, q: any = (p: any = () => 1) => p) => [p.name, q.name, q().name].join("|");
class M { m(p: any = class {}): any { return p.name; } static s(q: any = function () {}): any { return q.name; } }
console.log(defaults(), arrow(), new M().m(), M.s());
export {};
