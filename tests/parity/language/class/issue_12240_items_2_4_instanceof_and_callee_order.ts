// #12240 items 2 and 4 (review follow-ups to the class-table S5 change).
// Item 4: in `o.m(arg())` the callee is read before the arguments are
// evaluated, so an argument that patches the method must not change which
// function this call runs (cold, after warm-up on a typed direct arm, and
// for an inherited method). Item 2: `instanceof` over receivers whose shape
// identity is not CLASS|id (anonymous and factory classes, Object.create,
// a __proto__ literal, setPrototypeOf) must agree with Node.
class C {
  m(x: number): string {
    return "orig" + x;
  }
}
class D extends C {}

function patchC(): number {
  C.prototype.m = function (x: number) {
    return "patched" + x;
  };
  return 1;
}
const original = C.prototype.m;
function typed(o: C, f: () => number): string {
  return o.m(f());
}

const c = new C();
console.log("cold", c.m(patchC()), c.m(2));
C.prototype.m = original;
let last = "";
for (let i = 0; i < 2000; i++) last = typed(c, () => 0);
console.log("warm", last);
console.log("warm-patch", typed(c, patchC), typed(c, () => 3));
C.prototype.m = original;
const d = new D();
for (let i = 0; i < 2000; i++) last = typed(d, () => 0);
console.log("inherited-patch", typed(d, patchC), typed(d, () => 4));
C.prototype.m = original;
const obj: any = {
  m(x: number) {
    return "own" + x;
  },
};
console.log(
  "own-patch",
  obj.m(
    ((): number => {
      obj.m = () => "replaced";
      return 5;
    })(),
  ),
  obj.m(6),
);

// Item 2.
const Anon = class {};
const anon = new Anon();
function factory() {
  return class Made {
    k = 1;
  };
}
const F1 = factory();
const F2 = factory();
const f1 = new F1();
const created = Object.create(C.prototype);
const literal: any = { __proto__: D.prototype };
const reparented: any = {};
Object.setPrototypeOf(reparented, D.prototype);
const moved = new C();
Object.setPrototypeOf(moved, Anon.prototype);
class G<T> {
  v?: T;
}
const g = new G<number>();
console.log(
  "instanceof",
  anon instanceof Anon,
  anon instanceof C,
  f1 instanceof F1,
  f1 instanceof F2,
  created instanceof C,
  created instanceof D,
  literal instanceof D,
  literal instanceof C,
  reparented instanceof C,
  moved instanceof C,
  moved instanceof Anon,
  g instanceof G,
  ({}) instanceof C,
);
