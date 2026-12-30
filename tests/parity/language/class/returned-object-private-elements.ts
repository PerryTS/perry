// A base constructor returns another object, and the derived class puts its
// private elements there: objects, arrays, functions, maps and classes.
class Returns {
  constructor(o: any) {
    return o;
  }
}
class Field extends (Returns as any) {
  #x: any = new Map([["k", 1]]);
  #n: any = 1;
  #list: any[] = [];
  static has(o: any) { return `${#x in o} ${#n in o}`; }
  static read(o: any) { return o.#x.get("k"); }
  static write(o: any) { o.#n = 7; return o.#n; }
  static update(o: any) { o.#n += 1; o.#n++; return o.#n; }
  static push(o: any) { o.#list.push(1); return o.#list.length; }
  static optional(o: any) { return o?.#n; }
  static assign(o: any) { [o.#n] = [3]; o.#n ??= 4; return o.#n; }
}
class Both extends (Returns as any) {
  #f = () => "field";
  #m() { return "method"; }
  get #g() { return "getter"; }
  static call(o: any) { return `${o.#f()} ${o.#m()} ${o.#g}`; }
}
const attempt = (run: () => any) => {
  try {
    return String(run());
  } catch (e: any) {
    return e.constructor.name;
  }
};

const makers: Record<string, () => any> = {
  plain: () => ({ a: 1 }),
  deletedKey: () => {
    const o: any = { a: 1, b: 2 };
    delete o.a;
    o.z = 1;
    return o;
  },
  manyKeys: () => {
    const o: any = {};
    for (let i = 0; i < 40; i++) o["p" + i] = i;
    return o;
  },
  frozen: () => Object.freeze({ a: 1 }),
  array: () => [1, 2],
  func: () => function () {},
  map: () => new Map(),
  class: () => class {},
  classWithStatics: () =>
    class {
      static s = 1;
      static #p = 2;
      static g() { return this.#p; }
    },
  subclass: () => class extends Array {},
  classWithDeletedKey: () => {
    const c: any = class { static a = 1; static b = 2; };
    delete c.a;
    c.z = 3;
    return c;
  },
};
const F: any = Field;
const B: any = Both;
for (const name in makers) {
  const owner = makers[name]();
  const other = makers[name]();
  new F(owner);
  const out: string[] = [];
  for (const op of ["has", "read", "write", "update", "push", "optional", "assign"]) {
    out.push(`${op} ${attempt(() => F[op](owner))}/${attempt(() => F[op](other))}`);
  }
  new B(owner);
  out.push(`call ${attempt(() => B.call(owner))}/${attempt(() => B.call(other))}`);
  out.push(`again ${attempt(() => new F(owner) && "added")}`);
  out.push(`keys ${Reflect.ownKeys(owner).filter((k) => String(k).includes("#")).length}`);
  console.log(name, out.join(", "));
}

// Classes that are declared and named, and classes of a factory.
class Named {}
new F(Named);
console.log("named", F.read(Named), F.has(Named), F.update(Named), attempt(() => F.read(class {})));
class Factory {
  static make() {
    return class Inner extends (Returns as any) {
      #v = "v";
      static read(o: any) { return o.#v; }
      static write(o: any) { o.#v += "w"; return o.#v; }
    } as any;
  }
}
const First = Factory.make();
const Second = Factory.make();
class Holder {}
new First(Holder);
console.log("evaluation", attempt(() => First.write(Holder)), attempt(() => Second.read(Holder)));
new Second(Holder);
console.log("both", First.read(Holder), Second.write(Holder), First.read(Holder));
