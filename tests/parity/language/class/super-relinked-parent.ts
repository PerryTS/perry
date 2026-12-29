// parity-compile-argv: --allow-computed-proto-writes
// DECISIONS 217: this case writes "__proto__" through a computed or copied key,
// which stops a default build (exit 70); the flag gives the Node treatment tested here.
// super() constructs through the active function's [[Prototype]] at call time
// (SuperCall, GetSuperConstructor: ECMA-262 13.3.7.1, 13.3.7.2), so a relinked
// parent class is the one that runs.
function run(label: string, relink: (B: any, C: any) => void): void {
  class A { x: any = { zz: 1 }; }
  class C {}
  class B extends A {}
  class D extends B {}
  const make = () => {
    const b: any = new D();
    return typeof b.x;
  };
  relink(B, C);
  try {
    console.log(label, make());
  } catch (e: any) {
    console.log(label, "throws", e instanceof TypeError);
  }
}

run("setPrototypeOf", (B, C) => Object.setPrototypeOf(B, C));
run("dunder-proto", (B, C) => { B.__proto__ = C; });
run("assign-computed", (B, C) => Object.assign(B, { ["__proto__"]: C }));
run("null", (B) => Object.setPrototypeOf(B, null));
run("unchanged", () => {});

// The relinked parent's own fields and constructor run instead of A's.
class A2 { x: any = { zz: 1 }; }
class C2 { c = 7; constructor() { console.log("C2 ctor"); } }
class B2 extends A2 {}
class D2 extends B2 { d = 3; }
const make2 = () => {
  const b: any = new D2();
  return [typeof b.x, b.c, b.d].join(",");
};
console.log("before", make2());
Object.setPrototypeOf(B2, C2);
console.log("after", make2());

// An own constructor body's super() follows the relink too.
class A3 { x = 1; }
class C3 { y = 2; }
class B3 extends A3 { constructor() { super(); } }
const make3 = () => { const b: any = new B3(); return [b.x, b.y].join(","); };
console.log("own-before", make3());
Object.setPrototypeOf(B3, C3);
console.log("own-after", make3());
