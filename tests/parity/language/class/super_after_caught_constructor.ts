// A constructor that throws and is caught inside the constructor of another
// evaluation of the same class leaves `super` of the outer one unchanged.
class B1 { v() { return "b1"; } }
class B2 { v() { return "b2"; } }
const make = (B: any) => class extends B {
  q: any;
  constructor(other?: any) {
    super();
    if (other === 1) throw new Error("t");
    if (other) { try { new other(1); } catch {} }
    this.q = super.v();
  }
};
const A: any = make(B1), B: any = make(B2);
console.log("plain", new A().q, new B().q);
console.log("first around second", new A(B).q);
console.log("second around first", new B(A).q);

// The throw comes from a field initializer, or before `super()`.
let fail = false;
const boom = () => { if (fail) throw new Error("field"); return 1; };
const field = (P: any) => class extends P {
  a = boom();
  b = super.v();
  constructor(other?: any) {
    if (other === 1) throw new Error("early");
    super();
    if (other) {
      fail = true;
      for (let i = 0; i < 3; i++) { try { new other(); } catch {} }
      fail = false;
      try { new other(1); } catch {}
      (this as any).c = super.v();
    }
  }
};
const F1: any = field(B1), F2: any = field(B2);
const x = new F1(F2), y = new F2(F1), z = new F2(F2);
console.log(x.b, x.c, y.b, y.c, z.b, z.c, new F1().b, new F2().b);
