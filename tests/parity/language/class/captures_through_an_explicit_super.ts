// A parent class with captures, reached through super() written in the child,
// reads the call that declared it: calls in both orders, and recursion that
// evaluates an inner child before the outer one.
type Make = (n: number, inner: () => void) => any;
const makers: Record<string, Make> = {
  field: (n, inner) => {
    const k = "f" + n;
    class A { v = k; }
    inner();
    class C extends A { constructor() { super(); } }
    return C;
  },
  "constructor body": (n, inner) => {
    const k = "b" + n;
    class A { v: any; constructor() { this.v = k; } }
    inner();
    class C extends A { constructor() { super(); } }
    return C;
  },
  "super after statements": (n, inner) => {
    const k = "s" + n;
    class A { v = k; w: any; constructor(x: any) { this.w = x + k; } }
    inner();
    class C extends A { constructor() { const x = k + "-"; if (!x) throw x; super(x); } }
    return C;
  },
  "super in an arrow": (n, inner) => {
    const k = "a" + n;
    class A { v = k; w: any; constructor(x: any) { this.w = x + k; } }
    inner();
    class C extends A { constructor() { const go = () => super(k + "+"); go(); } }
    return C;
  },
  "two levels": (n, inner) => {
    const k = "l" + n, j = "j" + n;
    class A { v = k; w: any; constructor(x: any) { this.w = x + k; } }
    inner();
    class B extends A { y = j; z: any; constructor(x: any) { super(x + j); this.z = j + k; } }
    class C extends B { constructor() { super("c"); } }
    return C;
  },
  "class expression": (n, inner) => {
    const k = "e" + n;
    const A = class { v = k; w: any; constructor(x: any) { this.w = x + k; } g() { return k; } };
    inner();
    return class extends A { u: any; constructor() { super(1); this.u = super.g(); } };
  },
  "child without captures of its own": (n, inner) => {
    const k = "n" + n;
    class A { v: any; constructor(...rest: any[]) { this.v = [k, rest.length]; } }
    inner();
    class C extends A { constructor() { super(1, 2); } }
    return C;
  },
};
for (const [name, make] of Object.entries(makers)) {
  for (const order of [[2, 1], [1, 2]]) {
    const classes = order.map((n) => make(n, () => {}));
    console.log(name, order.join(), JSON.stringify(classes.map((C) => new C())));
  }
  const nested: any[] = [];
  const recurse = (n: number): void => {
    const Made = make(n, () => { if (n > 0) recurse(n - 1); });
    nested.push(new Made(), Reflect.construct(Made, []));
    nested.push(Made);
  };
  recurse(2);
  console.log(name, "nested", JSON.stringify(nested.map((x) => (typeof x === "function" ? new x() : x))));
}

// The child is constructed where it is declared.
function direct(n: number): any[] {
  const k = "d" + n;
  class A { v = k; w: any; constructor(x: any) { this.w = x + k; } }
  const inner = n > 0 ? direct(n - 1) : [];
  class C extends A { constructor() { super("x"); } }
  return [new C(), ...inner, new C()];
}
console.log(JSON.stringify(direct(2)), JSON.stringify(direct(0)), JSON.stringify(direct(1)));
