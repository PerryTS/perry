// A direct `eval` of a run-time text in every member form of a class. A class
// body is strict code (ECMA-262 11.2.2): the call is allowed, and only an
// assignment to `eval` is an early error.
const text = (s: string): string => s.split("").join("");
const show = (label: string, run: () => unknown): void => {
  try { console.log(label, run()); } catch (e: any) { console.log(label, e.name); }
};
class Base { tag(): string { return "base"; } }
class Forms extends Base {
  field = eval(text("40 + 2"));
  arrow = (s: string) => eval(s);
  receiver = eval(text("this instanceof Forms"));
  static sfield = eval(text("'static ' + (this === Forms)"));
  static block: unknown;
  static { this.block = eval(text("this.sfield.length")); }
  kept: unknown;
  #hidden = 5;
  constructor(s: string) { super(); this.kept = eval(s); }
  method(s: string, a = 1) { let local = 10; const r = eval(s); return [r, a, local].join(); }
  static smethod(s: string) { return eval(s); }
  get getter() { return eval(text("this.field + 1")); }
  set setter(s: string) { this.kept = eval(s); }
  static get sgetter() { return eval(text("this === Forms")); }
  #priv(s: string) { return eval(s); }
  static #spriv(s: string) { return eval(s); }
  callPriv(s: string) { return this.#priv(s) + "," + Forms.#spriv(s) + "," + this.#hidden; }
  inner(s: string) { const own = "own"; return [1, 2].map((n) => eval(s) + own.length).join(); }
  nested(s: string) { return (() => (() => eval(s))())(); }
  fn(s: string) { return (function (this: any) { return eval(s); }).call("other"); }
  ["comp" + "uted"](s: string) { return eval(s); }
  byDefault(s = text("7 * 6"), v = eval(s)) { return v; }
  *gen(s: string) { yield eval(s); }
  async later(s: string) { return eval(s); }
  twice(s: string) { eval(s); return eval(s); }
  parens(s: string) { return (eval)(s); }
  extra(s: string) { let n = 0; const r = (eval as any)(s, n++, n++); return r + ":" + n; }
  indirect(s: string) { return (0, eval)(s); }
}
const f = new Forms(text("typeof this"));
show("field", () => f.field);
show("arrow", () => f.arrow(text("this.field")));
show("receiver", () => f.receiver);
show("static field", () => Forms.sfield);
show("static block", () => Forms.block);
show("constructor", () => f.kept);
show("method", () => f.method(text("a = a + 1, local = 11, s.length > 3")));
show("static method", () => Forms.smethod(text("this === Forms")));
show("getter", () => f.getter);
show("setter", () => { f.setter = text("[1, 2, 3].length"); return f.kept; });
show("static getter", () => Forms.sgetter);
show("private", () => f.callPriv(text("typeof this")));
show("arrow inside", () => f.inner(text("own + n + this.field")));
show("nested arrows", () => f.nested(text("this === f")));
show("function inside", () => f.fn(text("String(this)")));
show("computed", () => (f as any).computed(text("this.field")));
show("default", () => f.byDefault());
show("generator", () => [...f.gen(text("this.field"))].join());
show("twice", () => f.twice(text("this.field += 1")));
show("parentheses", () => f.parens(text("this.field")));
show("extra arguments", () => f.extra(text("'x'")));
show("indirect", () => f.indirect(text("typeof this === 'object' && !('field' in this)")));
show("own var", () => f.method(text("var added = 3; added")));
show("var stays inside", () => f.twice(text("typeof kept0 + (() => { var kept0 = 1; return kept0; })()")));
show("undeclared", () => f.method(text("notDeclared = 1")));
const Expr = class { m(s: string) { return eval(s); } };
show("class expression", () => new Expr().m(text("typeof this.m")));
const literal = { m(s: string) { return eval(s); }, get g() { return eval(text("this === literal")); } };
show("object literal", () => literal.m(text("this === literal")) + "," + literal.g);
f.later(text("this.field")).then((v) => console.log("async", v));
