// R-NEW-CLASS: `new C(...)` inside a run-once bundler wrapper, where the
// callee is a wrapper-local class binding read by the class's own methods
// (bun/esbuild `__commonJS` shape). Every construct must equal the generic one.
var __commonJS = (cb: any, mod?: any) => () =>
  (mod || cb((mod = { exports: {} }).exports, mod), mod.exports);

var require_lib = __commonJS((exports: any) => {
  const scale = 10;
  let made = 0;
  class Vector {
    items: any[];
    constructor(n?: number) {
      this.items = [];
      made++;
      if (n !== undefined) this.items.push(n * scale);
    }
    append(x: any) { this.items.push(x); return this; }
    copy() { const v = new Vector(); for (const x of this.items) v.append(x); return v; }
    tag() { return new.target === undefined ? "call" : "?"; }
  }
  // A class named like a global, shadowing it inside the wrapper.
  class Set {
    store: any;
    constructor() { this.store = new Vector(); }
    add(x: any) { this.store.append(x); }
    size() { return this.store.items.length; }
    static make() { return new Set(); }
  }
  class Base {
    kind: string; nt: boolean;
    constructor(k: string) { this.kind = k; this.nt = new.target === Derived; }
  }
  class Derived extends Base {
    extra: number;
    constructor() { super("derived"); this.extra = scale + made; }
    clone() { return new Derived(); }
    base() { return new Base("plain"); }
  }
  class NoCtor {
    v = scale * 2;
    again() { return new NoCtor(); }
  }
  class Returns {
    constructor() { return { replaced: true } as any; }
    again() { return new Returns(); }
  }
  exports.run = () => {
    const v = new Vector(1).copy().copy();
    console.log(v.items.join(","), v instanceof Vector, Object.getPrototypeOf(v) === Vector.prototype);
    const s = Set.make();
    s.add(1); s.add(2);
    console.log(s.size(), s instanceof Set, s.constructor.name, typeof globalThis.Set);
    const d = new Derived().clone();
    console.log(d.kind, d.nt, d.extra > 0, d instanceof Base, d.base().nt);
    console.log(new NoCtor().again().v, JSON.stringify((Returns.prototype as any).again.call(null)));
    console.log("made", made);
  };
});
require_lib().run();
require_lib().run();
