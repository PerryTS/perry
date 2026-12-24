// A class of a function reached before its declaration: by a class or a
// function above it, directly, or by another case of a switch. It is in its
// dead zone until the declaration has run, and an ordinary class after.
const p = (name: string, k: () => any) => {
  try { console.log(name, String(k())); } catch (e) { console.log(name, String(e)); }
};
const uses: Array<() => void> = [
  () => {
    class A { m() { return new C().g(); } }
    let x = 1;
    p("method early", () => new A().m());
    class C { g() { return x; } }
    x++;
    p("method", () => new A().m());
  },
  () => {
    class A { m() { return new C().g(); } }
    p("method, later binding, early", () => new A().m());
    class C { g() { return x; } }
    let x = 1;
    p("method, later binding", () => new A().m());
  },
  () => {
    class A { m() { return new C().f; } }
    p("field early", () => new A().m());
    class C { f = x; }
    p("field between", () => new A().m());
    let x = 1;
    p("field", () => new A().m());
  },
  () => {
    class A { m() { return C.s(); } }
    let x = 1;
    p("static method early", () => new A().m());
    class C { static s() { return x; } }
    x++;
    p("static method", () => new A().m());
  },
  () => {
    class A { m() { return new C().f; } }
    let x = 1;
    p("constructor early", () => new A().m());
    class C { f: any; constructor() { x++; this.f = x; } }
    p("constructor", () => new A().m());
  },
  () => {
    class A { m(): any { return C; } }
    p("value early", () => new A().m());
    p("typeof early", () => typeof C);
    let x = 5;
    class C { g() { return x; } }
    x = 6;
    p("value", () => new (new A().m())().g());
    p("typeof", () => typeof C);
  },
  () => {
    p("function early", () => make());
    let x = 7;
    class C { v = x; }
    function make() { return new C().v; }
    p("function", () => make());
  },
  () => {
    p("function through a function, early", () => outer());
    let x = 8;
    class C { static v = x; }
    function outer() { return inner(); }
    function inner() { class E extends C {} return E.v; }
    p("function through a function", () => outer());
  },
  () => {
    p("instanceof early", () => ({}) instanceof C);
    class C {}
    p("instanceof", () => new C() instanceof C);
  },
  () => {
    p("extends early", () => { class D extends C {} return new D().v; });
    let x = 9;
    class C { v = x; }
    p("extends", () => { class D extends C {} return new D().v; });
  },
  () => {
    const late = () => C;
    p("arrow early", () => late());
    { class C { v = 1; } p("inner class of the same name", () => new C().v); }
    class C { static v = 2; }
    p("arrow", () => late().v);
    p("same class", () => late() === C);
  },
];
uses.forEach((use) => { use(); use(); });

function inSwitch(k: number) {
  switch (k) {
    case 1: class In { static s = k; v = k + 1; }
    case 0: p("switch " + k, () => new In().v + In.s);
  }
}
for (const k of [0, 1, 0]) inSwitch(k);

function loop(n: number) {
  const all: any[] = [];
  for (let i = 0; i < n; i++) {
    const get = () => new C().v;
    p("loop early " + i, get);
    class C { v = i; }
    all.push(get);
  }
  return all.map((g) => g()).join(",");
}
p("loop", () => loop(3));

const objects = {
  get early() { const g = () => C.v; p("getter early", g); class C { static v = 3; } return g(); },
  *each() { const g = () => C.v; p("generator early", g); yield 1; class C { static v = 4; } yield g(); },
  async later() { const g = () => C.v; p("async early", g); await null; class C { static v = 5; } return g(); },
};
p("getter", () => objects.early);
p("generator", () => [...objects.each()]);
objects.later().then((v) => console.log("async", v));
