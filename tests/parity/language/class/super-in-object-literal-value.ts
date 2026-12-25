// `super` in a value of an object literal is the `super` of the class element around it, whatever else the
// literal holds; `super` in a method of the literal starts at the literal's prototype.
const k: any = "m";
class P {
  m(v: any): any { return "proto" + v + typeof this; }
  static m(v: any): any { return "static" + v + typeof this; }
  get w(): any { return "w"; }
}
class A extends P {
  field: any = { [k + 1]: 1, m() { return super.toString(); }, a: super.m(1), g: () => super.m(2), ["c" + super.m(3)]: super.w, h: () => () => super[k](4) };
  accessor1: any = { get q() { return 1; }, a: super.m(5), g: () => super.w };
  made: any;
  static field: any = { __proto__: null, a: super.m(1), g: () => super.m(2) };
  static made: any;
  constructor() { super(); this.made = { ...{ z: 1 }, a: super.m(1), get q() { return 1; }, g: () => super.m(2), t: this, ["u"]: super.m(3) }; }
  static { this.made = { get q() { return 1; }, a: super.m(1), g: () => super.m(2) }; }
  n(): any { return { [k]: super.m(5), get q() { return 1; }, g: () => super.w }; }
  later: any = () => ({ [k]: super.m(6), m2() { return super.valueOf === Object.prototype.valueOf; }, g: () => super.m(7) });
}
const o: any = new A(), S: any = A;
console.log(o.field.a, o.field.g(), Object.keys(o.field).join(), o.field.h()(), o.field.m());
console.log(o.accessor1.a, o.accessor1.g(), S.field.a, S.field.g(), S.made.a, S.made.g());
console.log(o.made.a, o.made.g(), o.made.t === o, o.made.u, o.n().m, o.n().g(), o.later().m, o.later().g(), o.later().m2());
function make(Q: any): any {
  return class extends Q {
    v: any = { [k + 1]: 1, a: super.m(1), g: () => super.m(2) };
    static s: any = { __proto__: null, a: super.m(1), g: () => super.m(2) };
  };
}
class P2 extends P { m(v: any): any { return "two" + super.m(v); } static m(v: any): any { return "stwo" + super.m(v); } }
for (const C of [make(P), make(P2)]) { const c = new C(); console.log(c.v.a, c.v.g(), C.s.a, C.s.g()); }
export {};
