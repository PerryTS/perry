// A class keeps the captures of the call that declared it, when an inner call
// evaluates the subclass first.
function plain(n: number): string[] {
  const k = "k" + n;
  class A {
    g() {
      return k;
    }
  }
  const inner: string[] = n > 0 ? plain(n - 1) : [];
  class B extends A {}
  const linked = Object.getPrototypeOf(B) === A;
  return [`${new B().g()}/${new A().g()}/${A.prototype.g.call(new B())}/${linked}`, ...inner];
}
console.log(plain(3).join());

function members(n: number, seen: unknown[]): unknown[] {
  const k = "h" + n;
  class A {
    v = k;
    static s = k;
    static t() {
      return k;
    }
    get p() {
      return k;
    }
    g() {
      return k;
    }
  }
  if (n > 0) members(n - 1, seen);
  class B extends A {
    g() {
      return "B" + super.g() + k;
    }
    static t() {
      return "S" + super.t();
    }
  }
  const b = new B();
  seen.push(b.g(), b.v, b.p, B.t(), B.s);
  return seen;
}
console.log(members(3, []).join());

function expressions(n: number): string[] {
  const k = "e" + n;
  const A = class {
    g() {
      return k;
    }
  };
  const inner: string[] = n > 0 ? expressions(n - 1) : [];
  const B = class extends A {
    q() {
      return super.g();
    }
  };
  return [new B().g(), new B().q(), ...inner];
}
console.log(expressions(2).join());

const made: any[] = [];
function collect(n: number) {
  const k = "t" + n;
  class A {
    g() {
      return k;
    }
  }
  if (n) collect(n - 1);
  class B extends A {}
  made.push(B);
}
collect(2);
collect(1);
console.log(made.map((B) => new B().g()).join());

function levels(n: number): unknown[] {
  const k = "l" + n;
  class A {
    v = k;
    g() {
      return k;
    }
  }
  const inner: unknown[] = n > 0 ? levels(n - 1) : [];
  class B extends A {}
  class C extends B {
    g() {
      return "C" + super.g();
    }
  }
  const c = new C();
  const linked =
    Object.getPrototypeOf(B.prototype) === A.prototype &&
    Object.getPrototypeOf(C.prototype) === B.prototype;
  return [c.g(), c.v, c instanceof A, linked, B.prototype.g === A.prototype.g, ...inner];
}
console.log(levels(3).join());
