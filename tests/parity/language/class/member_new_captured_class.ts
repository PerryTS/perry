// Regression test for #5437 (W6): a member-callee construct `new ns.C()` of a function-nested class
// that captured an enclosing-scope local DROPPED the captures, so every method that read a captured
// local saw `undefined`.
// Class names are unique per case (distinct classes in one module) so the
// shapes are isolated from one another.

// 1. single object capture, no own ctor, member-new.
function mkMin() {
  const o = { m: "OK" };
  class CMin { r() { return o.m; } }
  return { CMin };
}
const nsMin = mkMin();
console.log("1=" + new nsMin.CMin().r());

// 2. inheritance: sub + base both capture, member-new of the sub.
function mkInherit() {
  const o = { m: "OBJ" };
  class BaseInh { ro() { return o.m; } }
  class SubInh extends BaseInh { rs() { return o.m + "!"; } }
  return { BaseInh, SubInh };
}
const nsInh = mkInherit();
const sInh = new nsInh.SubInh();
console.log("2=" + sInh.ro() + "," + sInh.rs());

// 3. multiple captures (object + closure + string) + inheritance.
function mkMulti() {
  const a = { x: "AX" };
  const b = () => "BCLO";
  const c = "CSTR";
  class BaseMulti { ra() { return a.x; } rc() { return c; } }
  class SubMulti extends BaseMulti { rb() { return b(); } ra2() { return a.x; } }
  return { SubMulti };
}
const nsMulti = mkMulti();
const sMulti = new nsMulti.SubMulti();
console.log("3=" + sMulti.ra() + "," + sMulti.rb() + "," + sMulti.rc() + "," + sMulti.ra2());

// 4. a USER ctor taking args alongside captures — the user arg must bind to
// the user param and the capture must come from the snapshot (the tail-split
// must NOT pull the lone user arg into the capture slot).
function mkUserCtor() {
  const cap = { k: "CAP" };
  class CUser {
    n: string;
    constructor(n: string) { this.n = n; }
    get() { return this.n + "/" + cap.k; }
  }
  return { CUser };
}
const nsUser = mkUserCtor();
console.log("4=" + new nsUser.CUser("ARG").get());

// 5. class declared in a NESTED function, capturing two scopes' locals.
function outer() {
  const tag = "OUTER";
  function inner() {
    const local = { v: "INNER" };
    class CNest { both() { return tag + ":" + local.v; } }
    return { CNest };
  }
  return inner();
}
const nsNest = outer();
console.log("5=" + new nsNest.CNest().both());
