// The home object of `super` in class elements (ECMA-262 15.7.10, 15.7.14, 13.3.7):
// the class in a static field or static block, its `prototype` in a constructor
// or instance field, also in arrows and in a class that is evaluated twice.
const m: any = "m", w: any = "w";
const xs: any[] = [4, 5, 6];
function who(t: any): string {
  return typeof t === "function" ? "class " + t.name : t === undefined ? "none" : "instance of " + t.constructor.name;
}
class P {
  m(...v: any[]): any { return "proto(" + v.join() + ") " + who(this); }
  static m(...v: any[]): any { return "static(" + v.join() + ") " + who(this); }
  get w(): any { return "proto-w " + who(this); }
  static get w(): any { return "static-w " + who(this); }
  t(s: any, ...v: any[]): any { return "proto-t " + s.join("|") + v + who(this); }
  static t(s: any, ...v: any[]): any { return "static-t " + s.join("|") + v + who(this); }
}
class P2 extends P {
  m(...v: any[]): any { return "second " + super.m(...v); }
  static m(...v: any[]): any { return "second " + super.m(...v); }
}
function show(title: string, C: any): void {
  const o = new C();
  for (const [at, t] of [["static", C], ["instance", o]] as any[]) {
    console.log(title, at, t.call, "/", t.key, "/", t.read, "/", t.keyRead, "/", t.spread, "/", t.tag, "/", t.opt, "/", t.missing);
    console.log(title, at, "arrow", t.arrow(), "/", t.nested()(), "/", t.optArrow(), "/", t.keyArrow(), "/", t.tagArrow());
  }
}

class Top extends P {
  static call: any = super.m(1);
  static key: any = super[m](2);
  static read: any = super.w;
  static keyRead: any = super[w];
  static spread: any = super[m](...xs);
  static tag: any = super.t`a${1}b`;
  static opt: any = super.m?.(3);
  static missing: any = (super.toFixed as any)?.(3);
  static arrow: any = () => super.m(1) + super.w;
  static nested: any = () => () => super.m(1, ...xs);
  static optArrow: any = () => super.m?.(...xs);
  static keyArrow: any = () => super[m](1) + super[w];
  static tagArrow: any = () => super.t`a${1}b`;
  call: any = super.m(1);
  key: any = super[m](2);
  read: any = super.w;
  keyRead: any = super[w];
  spread: any = super[m](...xs);
  tag: any = super.t`a${1}b`;
  opt: any = super.m?.(3);
  missing: any = (super.toFixed as any)?.(3);
  arrow: any = () => super.m(1) + super.w;
  nested: any = () => () => super.m(1, ...xs);
  optArrow: any = () => super.m?.(...xs);
  keyArrow: any = () => super[m](1) + super[w];
  tagArrow: any = () => super.t`a${1}b`;
}
show("top", Top);

function make(Q: any): any {
  class Made extends Q {
    static call: any = super.m(1);
    static key: any = super[m](2);
    static read: any = super.w;
    static keyRead: any = super[w];
    static spread: any = super[m](...xs);
    static tag: any = super.t`a${1}b`;
    static opt: any = super.m?.(3);
    static arrow: any = () => super.m(1) + super.w;
    static nested: any = () => () => super.m(1, ...xs);
    static optArrow: any = () => super.m?.(...xs);
    static keyArrow: any = () => super[m](1) + super[w];
    static tagArrow: any = () => super.t`a${1}b`;
    call: any = super.m(1);
    key: any = super[m](2);
    read: any = super.w;
    keyRead: any = super[w];
    spread: any = super[m](...xs);
    tag: any = super.t`a${1}b`;
    opt: any = super.m?.(3);
    arrow: any = () => super.m(1) + super.w;
    nested: any = () => () => super.m(1, ...xs);
    optArrow: any = () => super.m?.(...xs);
    keyArrow: any = () => super[m](1) + super[w];
    tagArrow: any = () => super.t`a${1}b`;
  }
  return Made;
}
const First = make(P), Second = make(P2);
show("first", First);
show("second", Second);

function makeElements(Q: any): any {
  return class Elements extends Q {
    static block: any;
    static later: any;
    a: any;
    b: any;
    #p: any = super.m("private");
    static {
      this.block = super.m(1) + super[m](2) + super.m?.(3) + super.w;
      this.later = () => super.m(...xs) + super[w];
    }
    constructor() {
      super();
      this.a = super.m(1) + super[m](2) + super.m?.(3) + super.w;
      this.b = () => super.m(...xs) + super[w] + this.#p;
    }
  };
}
for (const C of [makeElements(P), makeElements(P2)]) {
  const o = new C();
  console.log(C.block, "/", C.later(), "/", o.a, "/", o.b());
}

// The computed names of a class run with the `super` around the class, its elements with their own.
class Outer extends P {
  make(): any {
    class Inner extends P2 {
      static s: any = super.m("inner");
      i: any = () => super.m("inner");
      [super.m("name")]: any = super.m("value");
    }
    return Inner;
  }
}
const Inner = new Outer().make();
console.log(Inner.s, "/", new Inner().i(), "/", JSON.stringify(new Inner()));

// The parent is read when the reference is evaluated (13.3.7.3).
class Moved extends P {
  static s: any = () => super.m(1);
  i: any = () => super.m(1);
}
const moved: any = new Moved();
Object.setPrototypeOf(Moved, { m: () => "new static" });
Object.setPrototypeOf(Moved.prototype, { m: () => "new proto" });
console.log((Moved as any).s(), "/", moved.i());

class Later extends P {
  static s: any = async () => { const a = super.w; await 0; return a + super.m?.(1); };
  i: any = async () => { await 0; return super.m(1) + super[w]; };
}
console.log(await (Later as any).s(), "/", await (new Later() as any).i());
export {};
