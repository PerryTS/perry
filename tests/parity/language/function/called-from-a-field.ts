// A function of every kind, and a value that is none, called from a field.
class Box {
  f: any;
  g: any;
  h?: any;
  n = 3;
  constructor(o: any = {}) {
    this.f = o.f;
    this.g = o.g ?? (() => 1);
    this.h = o.h;
  }
  run(x: any) {
    return [this.f(x), this.g(x), this.h?.(x)];
  }
}
const o = {
  n: 9,
  m(x: any) {
    return this.n + x;
  },
};
const check = (name: string, options: any, x: any = 1) => {
  try {
    console.log(name, new Box(options).run(x));
  } catch (e: any) {
    console.log(name, e.name, e.message);
  }
};
check("method", { f: o.m });
check("bound", { f: o.m.bind(o) });
check("arrow", { f: (x: any) => x * 2, h: o.m });
check("function", { f: function (this: any, x: any) { return this.n * x; } }, 5);
check("proxy", { f: new Proxy(o.m, {}) });
check("builtin", { f: Math.abs, h: String }, -4);
check("class", { f: Box });
check("nothing", {});
check("string", { f: "s" });
check("symbol", { f: Symbol("s") });
check("buffer", { f: Buffer.from("abc") });
