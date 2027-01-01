// A factory class applied twice in one chain: what belongs to each evaluation.
const show = (v: any) => console.log(JSON.stringify(v));
class Root {}
const withField = (Base: any, key: string, value: any) => class extends Base { [key] = value; };
const A = withField(Root, "a", 1);
const B = withField(A, "b", 2);
const C = withField(B, "c", 3);
show(new A()); show(new B()); show(new C()); show(new A());
const withCtor = (Base: any, key: string) => class extends Base {
  [key]: any = key;
  constructor(...args: any[]) { super(...args); (this as any)["ctor_" + key] = Object.keys(this).join(); }
};
const D = withCtor(withCtor(Root, "x"), "y");
show(new D());
const withPrivate = (Base: any, key: string) => class extends Base {
  #p = key;
  [key + "1"] = this.#p;
  [key + "2"] = 2;
  static [key + "s"] = key;
  read() { return this.#p; }
};
const P1 = withPrivate(Root, "p"), P2 = withPrivate(P1, "q");
show(new P2()); show(Object.keys(P2)); show(Object.keys(P1)); show((new P2() as any).read());
class Leaf extends withField(withField(Root, "l", 1), "m", 2) { own = 3; }
show(new Leaf());
function decl(Base: any, key: any) { class Named extends Base { [key] = 1; } return Named; }
const s1 = Symbol("s1"), s2 = Symbol("s2");
const N = decl(decl(Root, s1), s2);
console.log(Reflect.ownKeys(new N()).map(String).join());
const between = (Base: any) => class extends Base { mid = 1; };
show(new (withField(between(withField(Root, "u", 1)), "v", 2))());
show(Reflect.construct(A, [], B));
const noBase = (key: string) => class { [key] = 1; };
const X = noBase("n1"), Y = noBase("n2");
show(new X()); show(new Y());
class Z extends (X as any) { [Object("z")] = 1; } show(new Z());
const arrow = (Base: any, key: string) => class extends Base { [key] = () => key; };
const AR: any = new (arrow(arrow(Root, "f"), "g"))();
show([AR.f(), AR.g()]);
export {};
