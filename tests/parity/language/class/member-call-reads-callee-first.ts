// A call of a private member reads the callee once, before its arguments.
const log: string[] = [];
const run = (name: string, f: () => unknown) => {
  try {
    console.log(name, f(), log.join());
  } catch (e: any) {
    console.log(name, e.constructor.name, e.message, log.join());
  }
  log.length = 0;
};
const arg = (v: number) => (log.push("arg"), v);

class Getter {
  #n = 7;
  get #g() {
    log.push("get");
    return function (this: Getter, ...a: any[]) {
      log.push("call");
      return [...a.map(String), this.#n].join("/");
    };
  }
  static get #s() {
    return (v: number) => v + 1;
  }
  set #w(_v: number) {}
  call(o: any) { return o.#g(arg(1)); }
  spread(o: any, a: number[]) { return o.#g(...a); }
  tag(o: any) { return o.#g`a${1}b`; }
  optional(o: any) { return o.#g?.(arg(2)); }
  setterOnly(o: any) { return o.#w(arg(1)); }
  static twice() { return this.#s(this.#s(1)); }
}
run("getter", () => new Getter().call(new Getter()));
run("getter spread", () => new Getter().spread(new Getter(), [1, 2]));
run("getter tag", () => new Getter().tag(new Getter()));
run("getter optional", () => new Getter().optional(new Getter()));
run("setter only", () => new Getter().setterOnly(new Getter()));
run("static getter", () => Getter.twice());
run("getter wrong object", () => new Getter().call({}));

class Field {
  #f: any = (v: number) => ["old", v].join();
  swap() { this.#f = (v: number) => ["new", v].join(); return 5; }
  other(o: any) { return o.#f(o.swap()); }
  own() { return this.#f(this.swap()); }
  optional() { return this.#f?.(this.swap()); }
}
class Derived extends Field {}
run("field", () => new Field().other(new Field()));
run("field own", () => new Field().own());
run("field optional", () => new Field().optional());
run("field derived", () => new Field().other(new Derived()));

class Method {
  #m(v: number) { return "m" + v; }
  #v = 1;
  brand(o: any) { return o.#m(arg(1)); }
  notCallable(o: any) { return (o as any).#v(arg(1)); }
  async later(o: any) {
    const f = async () => (log.push("await"), 3);
    return o.#m(await f());
  }
}
run("method", () => new Method().brand(new Method()));
run("method wrong object", () => new Method().brand({}));
run("not callable", () => new Method().notCallable(new Method()));

class Suspended {
  #f: any = (v: number) => "old" + v;
  get #g() { log.push("get"); return this.#f; }
  async swap() { log.push("swap"); this.#f = (v: number) => "new" + v; return 1; }
  async field() { return this.#f(await this.swap()); }
  async getter() { return this.#g(await this.swap()); }
}
(async () => {
  await new Method().later({}).catch((e) => console.log("await wrong object", e.constructor.name, log.join()));
  log.length = 0;
  console.log("await method", await new Method().later(new Method()), log.join());
  log.length = 0;
  console.log("await field", await new Suspended().field(), log.join());
  log.length = 0;
  console.log("await getter", await new Suspended().getter(), log.join());
})();
