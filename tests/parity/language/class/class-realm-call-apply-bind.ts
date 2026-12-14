// CLASSREALM: Function.prototype.call/apply/bind on class methods, first.
class P {
  v: number;
  constructor(v: number) {
    this.v = v;
  }
  add(a: number, b: number): number {
    return this.v + a + b;
  }
  static mul(this: any, a: number): number {
    return this.k * a;
  }
}
const p = new P(10);
console.log("call", P.prototype.add.call({ v: 1 }, 2, 3));
console.log("apply", P.prototype.add.apply(p, [4, 5]));
const bound = p.add.bind({ v: 100 }, 1);
console.log("bind", bound(2), bound.name, bound.length);
console.log("static call", P.mul.call({ k: 7 }, 3), P.mul.apply({ k: 2 }, [5]));
const sb = P.mul.bind({ k: 3 });
console.log("static bind", sb(4), typeof sb);
console.log("toString", typeof P.prototype.add.toString());
try {
  (P as any).call(null, 1);
  console.log("no throw");
} catch (e) {
  console.log("class call throws", (e as Error).constructor === TypeError);
}
