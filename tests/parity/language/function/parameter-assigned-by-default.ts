// A parameter assigned by a parameter initializer of the same list: the body's first read sees that value.
class Old { tag() { return "old"; } }
class New { tag() { return "new"; } }
const mk = (): any => new New();
// direct, read only
function a1(a: any, b: any = (a = mk())) { return a.tag(); }
// direct, body assigns after the read
function a2(a: any, b: any = (a = mk())) { const t = a.tag(); a = new Old(); return t + a.tag(); }
// nested in a call argument
function a3(a: any, b: any = String((a = mk()))) { const t = a.tag(); a = new Old(); return t; }
// in a closure the default calls
function a4(a: any, b: any = (() => { a = mk(); })()) { const t = a.tag(); a = new Old(); return t; }
// destructuring default
function a5(a: any, { x = (a = mk()) }: any = {}) { const t = a.tag(); a = new Old(); return t + (x === a ? "" : "!"); }
// the default is not taken: the argument stays
function a6(a: any, b: any = (a = mk())) { const t = a.tag(); a = new Old(); return t; }
// update operator in a default
function a7(n: any, b: any = n++) { const t = n; n = 0; return t; }
// first parameter defaulted itself
function a8(a: any = new Old(), b: any = (a = mk())) { const t = a.tag(); a = new Old(); return t; }
// an earlier default reads the parameter before the later default assigns it
function a9(a: any, b: any = a, c: any = (a = mk())) { const t = b.tag() + a.tag(); a = new Old(); return t; }
// arrow
const a10 = (a: any, b: any = (a = mk())) => { const t = a.tag(); a = new Old(); return t; };
// method
class K { m(a: any, b: any = (a = mk())) { const t = a.tag(); a = new Old(); return t; } }
console.log(a1(new Old()), a2(new Old()), a3(new Old()), a4(new Old()), a5(new Old()), a6(new Old(), 1), a7(1), a8(), a9(new Old()), a10(new Old()), new K().m(new Old()));
