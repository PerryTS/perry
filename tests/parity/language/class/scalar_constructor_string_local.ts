// A class constructed more than once in one body, whose constructor keeps a
// string in a local variable. The objects never leave the body.
class User { label: string; constructor(first: string, last: string) { const full = first + " " + last; this.label = full.trim(); } }
function two() { const a = new User("Ada", "L"), b = new User("Alan", "T"); return [a.label, b.label].join(); }
console.log("two", two());

class T { e: any; constructor(n: any) { const p = "x" + n; this.e = p; } }
const a = new T(1), b = new T(2), c = new T("s"); console.log("top", a.e, b.e, c.e);
let r = ""; for (let i = 0; i < 3; i++) { const t = new T(i); r += t.e; } console.log("loop", r);

// The local holds a string in the first copy only.
class Any { e: any; constructor(n: any) { const v = n; this.e = typeof v; } }
function kinds() { const a = new Any("s"), b = new Any(5), c = new Any({}), d = new Any(undefined); return [a.e, b.e, c.e, d.e].join(); }
console.log("kinds", kinds());

class Let { e: any; constructor(n: any) { let v = "a"; v += n; v = v + "!"; this.e = v; } }
const l1 = new Let(1), l2 = new Let(2); console.log("let", l1.e, l2.e);

class Base { e: any; constructor(n: any) { const p = `b${n}`; this.e = p; } }
class Implicit extends Base {} class Explicit extends Base { constructor(n: any) { super(n + "?"); } }
const i1 = new Implicit(1), i2 = new Implicit(2), x1 = new Explicit(1), x2 = new Explicit(2);
console.log("inherited", i1.e, i2.e, x1.e, x2.e);

const arrow = (n: any) => { const a = new T(n), b = new T(n + 1); return a.e + b.e; };
class Holder { read(n: any) { const a = new T(n), b = new T(n + 1); return a.e + b.e; } }
console.log("bodies", arrow(1), new Holder().read(3));
