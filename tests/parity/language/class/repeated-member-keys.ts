// A class may define one key more than once. The last definition is the
// member, a getter and a setter of one key join only when no method stands
// between them, and the key keeps the place of its first definition.
const K = "k";
const key = (name: string) => name;

function show(label: string, home: any, name: string) {
  const d: any = Object.getOwnPropertyDescriptor(home, name);
  if (!d) return console.log(label, "none");
  if ("value" in d) return console.log(label, typeof d.value, d.value.call(home), String(d.value));
  console.log(label, d.get ? String(d.get) : "-", d.set ? String(d.set) : "-");
}

class Literal {
  a() { return 1; }
  b() { return 1; }
  a() { return 2; }
  get c() { return 1; }
  c() { return 2; }
  d() { return 1; }
  get d() { return 2; }
  get e() { return 1; }
  e() { return 2; }
  set e(v) {}
  static s() { return 1; }
  static get s() { return 2; }
  static get t() { return 1; }
  static t() { return 2; }
}
for (const name of ["a", "b", "c", "d", "e"]) show("literal " + name, Literal.prototype, name);
for (const name of ["s", "t"]) show("literal static " + name, Literal, name);
console.log(Object.getOwnPropertyNames(Literal.prototype).join(), Object.getOwnPropertyNames(Literal).join());
const literal: any = new Literal();
console.log(literal.a(), literal.c(), literal.d, literal.e, (Literal as any).s, (Literal as any).t());

class Constant {
  get [K]() { return "getter"; }
  [K]() { return "method"; }
  static [K]() { return "method"; }
  static get [K]() { return "getter"; }
}
show("constant", Constant.prototype, "k");
show("constant static", Constant, "k");
console.log((new Constant() as any).k(), (Constant as any).k);

class Evaluated {
  get [key("a")]() { return 1; }
  [key("a")]() { return 2; }
  [key("b")]() { return 1; }
  get [key("b")]() { return 2; }
  get [key("c")]() { return 1; }
  [key("c")]() { return 2; }
  set [key("c")](v) {}
  get [key("d")]() { return 1; }
  d() { return 2; }
  e() { return 1; }
  get [key("e")]() { return 2; }
  get [key("f")]() { return 1; }
  set [key("f")](v) {}
  static get [key("s")]() { return 1; }
  static [key("s")]() { return 2; }
  static [key("t")]() { return 1; }
  static get [key("t")]() { return 2; }
  static get [key("u")]() { return 1; }
  static [key("u")]() { return 2; }
  static set [key("u")](v) {}
}
for (const name of ["a", "b", "c", "d", "e", "f"]) show("evaluated " + name, Evaluated.prototype, name);
for (const name of ["s", "t", "u"]) show("evaluated static " + name, Evaluated, name);
console.log(Object.getOwnPropertyNames(Evaluated.prototype).join());
const evaluated: any = new Evaluated();
console.log(evaluated.a(), evaluated.b, evaluated.c, evaluated.d(), evaluated.e, evaluated.f);
console.log((Evaluated as any).s(), (Evaluated as any).t, (Evaluated as any).u);

// Each evaluation of one class body names its members for itself.
const make = (x: string, y: string) =>
  class {
    get [key(x)]() { return "getter"; }
    [key(y)]() { return "method"; }
    static [key(x)]() { return "method"; }
    static get [key(y)]() { return "getter"; }
  };
for (const [x, y] of [["p", "p"], ["p", "q"], ["q", "p"], ["q", "q"]]) {
  const C: any = make(x, y);
  for (const name of new Set([x, y])) {
    show(`made ${x}${y} ${name}`, C.prototype, name);
    show(`made ${x}${y} static ${name}`, C, name);
  }
}

// Evaluated and literal static members of one key, in both orders.
class Mixed {
  static get [key("a")]() { return 1; }
  static a() { return 2; }
  static b() { return 1; }
  static get [key("b")]() { return 2; }
  static get [key("c")]() { return 1; }
  static set c(v) {}
  static get d() { return 1; }
  static [key("other")]() { return 1; }
  static d() { return 2; }
}
class Between {
  static get a() { return 1; }
  static get [key("a")]() { return 2; }
  static a() { return 3; }
  static b() { return 1; }
  static [key("b")]() { return 2; }
  static b() { return 3; }
}
for (const name of ["a", "b"]) show("evaluated between " + name, Between, name);
for (const name of ["a", "b", "c", "d"]) show("mixed static " + name, Mixed, name);
for (const x of ["m", "n", "m"]) {
  const C: any = class {
    static get [key(x)]() { return 1; }
    static m() { return 2; }
    static set n(v) {}
  };
  show("mixed made m", C, "m");
  show("mixed made n", C, "n");
}

let order = "";
const note = (name: string) => ((order += name), name);
class Effects {
  [note("x")]() { return 1; }
  [note("x")]() { return 2; }
}
console.log(order, (new Effects() as any).x());
