// A `static { }` block is no property (15.7.14 step 34): it runs also in a class
// whose computed static member is a generator.
const log: any[] = [];
const k = (x: any): any => { log.push(x); return x; };
class A {
  static { k("A.block"); }
  static *[k("gen")](): any { yield 1; yield 2; }
  static { k("A.second"); }
}
const B: any = class extends (k("heritage"), Object) {
  static [k("a")](): any { return "a"; }
  [k("b")]: any = k("instance");
  static [k("d")]: any = k("d.value");
  static { k("B.block"); }
  static async *[k("e")](): any { yield 3; }
  static x: any = k("x.value");
};
const f = (n: any): any => class extends A { static { k("f" + n); } static *[k("g" + n)](): any { yield n; } };
const F1: any = f(1), F2: any = f(2);
console.log(log.join());
console.log([...(A as any).gen()].join(), B.a(), [...F1.g1()].join(), [...F2.g2()].join(), [...F2.gen()].join());
new B();
B.e().next().then((r: any) => console.log(r.value, log.length));
export {};
