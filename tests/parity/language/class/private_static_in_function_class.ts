// Private static members of a class made inside a function, read through the
// class. Each evaluation of the class has its own.

class Q {
  x = 1;
  g() {
    return "Q" + this.x;
  }
}
class R {
  y = 5;
  x = 2;
  g() {
    return "R" + this.x;
  }
}

// The read meets another value at a join.
const joined = (n: number) => {
  class H {
    static #s: any = "s" + n;
    static #r: any = new R();
    static add(k: number) {
      let v: any = k;
      if (k > 1) v = H.#s;
      return v + 1;
    }
    static kind(k: number) {
      const v = k > 1 ? H.#s : 3;
      return typeof v === "number" ? "number" : "length " + v.length;
    }
    static call(k: number) {
      const v: any = k > 1 ? H.#r : new Q();
      return v.g() + v.x;
    }
  }
  return H;
};
const j1 = joined(1);
const j2 = joined(20);
console.log(j1.add(1), j1.add(2), j2.add(2));
console.log(j1.kind(1), j1.kind(2), j2.kind(2));
console.log(j1.call(1), j1.call(2), j2.call(2));

// A class expression, two evaluations alive at once, updates.
const counted = (n: number) => {
  const K = class {
    static #c: any = n;
    static inc() {
      return K.#c++;
    }
    static set(v: any) {
      K.#c = v;
    }
    static sum(k: number) {
      let t: any = 0;
      for (let i = 0; i < k; i++) t = t + K.#c;
      return t;
    }
  };
  return K;
};
const c1 = counted(10);
const c2 = counted(20);
console.log(c1.inc(), c1.inc(), c2.inc(), c1.sum(2), c2.sum(2));
c1.set("x");
console.log(c1.sum(3), c2.sum(3));

// Methods and accessors.
const members = (n: number) => {
  class H {
    static #v: any = "v" + n;
    static #m(k: number) {
      return k > 1 ? H.#v : k;
    }
    static get #a() {
      return H.#v;
    }
    static set #a(x: any) {
      H.#v = x;
    }
    static go(k: number) {
      const before = H.#m(k) + 1;
      const v = k > 1 ? H.#a : 0;
      H.#a = [v, n];
      return before + "|" + v + "|" + H.#v.length + "|" + H.#a[1];
    }
  }
  return H;
};
const m1 = members(1);
const m2 = members(2);
console.log(m1.go(1), m2.go(2), m1.go(1));

// Static blocks.
const blocks = (n: number) => {
  class H {
    static #p: any = "p";
    static out: any;
    static {
      H.#p += n;
      this.#p += "!";
      const v = n > 0 ? H.#p : 0;
      H.out = v + 1;
    }
    static p() {
      return H.#p;
    }
  }
  return H;
};
const b1 = blocks(1);
const b2 = blocks(2);
console.log(b1.p(), b2.p(), b1.out, b2.out);

// Nested classes with the same private name.
const nested = (n: number) => {
  class O {
    static #p: any = "o" + n;
    static make() {
      class I {
        static #p: any = ["i", n];
        static both(k: number) {
          const v = k > 0 ? I.#p : 0;
          return O.#z + v[1] + v.length;
        }
      }
      return I;
    }
    static #z: any = "z" + n;
    static p() {
      return O.#p;
    }
  }
  return O;
};
const o1 = nested(1);
const o2 = nested(2);
const i1 = o1.make();
const i2 = o2.make();
const i3 = o1.make();
console.log(o1.p(), o2.p(), i1.both(1), i2.both(1), i3.both(1));

// `#x in v`, a subclass and another evaluation as the receiver.
const branded = (n: number) => {
  class H {
    static #p: any = "h" + n;
    static has(v: any) {
      return #p in v;
    }
    static viaThis() {
      return this.#p;
    }
    static viaClass() {
      return H.#p;
    }
    static of(v: any) {
      return v.#p;
    }
  }
  class S extends H {}
  return { H, S };
};
const attempt = (f: () => any) => {
  try {
    return f();
  } catch (e: any) {
    return e.constructor.name;
  }
};
const r1 = branded(1);
const r2 = branded(2);
console.log(r1.H.has(r1.H), r1.H.has(r1.S), r1.H.has(r2.H), r2.H.has(r2.H));
console.log(r1.H.viaThis(), r2.H.viaThis(), r1.S.viaClass(), r2.S.viaClass());
console.log(attempt(() => r1.S.viaThis()), attempt(() => r1.H.of(r2.H)), attempt(() => r2.H.of(r2.H)));
