// A class reached before its declaration, in functions that run once: by a
// class or a function above it, directly, or by another case of a switch. It
// is in its dead zone until the declaration has run.
const p = (name: string, k: () => any) => {
  try { console.log(name, String(k())); } catch (e) { console.log(name, String(e)); }
};
(function () {
  class A { m() { return new C().g(); } }
  p("method, later binding, early", () => new A().m());
  class C { g() { return x; } }
  let x = 1;
  p("method, later binding", () => new A().m());
})();
(function () {
  class A { m() { return new C().f; } }
  p("field early", () => new A().m());
  class C { f = x; }
  p("field between", () => new A().m());
  let x = 1;
  p("field", () => new A().m());
})();
(function () {
  class A { m() { return new C().f; } }
  let x = 1;
  p("constructor early", () => new A().m());
  class C { f: any; constructor() { x++; this.f = x; } }
  p("constructor", () => new A().m());
})();
(function () {
  class A { m(): any { return C; } }
  p("value early", () => new A().m());
  p("typeof early", () => typeof C);
  let x = 5;
  class C { g() { return x; } }
  x = 6;
  p("value", () => new (new A().m())().g());
  p("typeof", () => typeof C);
})();
(function () {
  p("function early", () => make());
  let x = 7;
  class C { v = x; }
  function make() { return new C().v; }
  p("function", () => make());
})();
(function () {
  p("function through a function, early", () => outer());
  let x = 8;
  class C { static v = x; }
  function outer() { return inner(); }
  function inner() { class E extends C {} return E.v; }
  p("function through a function", () => outer());
})();
(function () {
  p("instanceof early", () => ({}) instanceof C);
  class C {}
  p("instanceof", () => new C() instanceof C);
})();
(function () {
  p("extends early", () => { class D extends C {} return new D().v; });
  let x = 9;
  class C { v = x; }
  p("extends", () => { class D extends C {} return new D().v; });
})();
(function () {
  const late = () => C;
  p("arrow early", () => late());
  { class C { v = 1; } p("inner class of the same name", () => new C().v); }
  class C { static v = 2; }
  p("arrow", () => late().v);
  p("same class", () => late() === C);
})();
(function (k: number) {
  switch (k) {
    case 1: class In { static s = k; v = k + 1; }
    case 0: p("switch " + k, () => new In().v + In.s);
  }
})(process.argv.length > 100 ? 1 : 0);
