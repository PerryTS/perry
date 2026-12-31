// A class member keyed by a constant string is the member that string names.
const Id = "~lib/Thing";
const Plain = "ctx";
const Num = "7";
const Proto = "__proto__";
const Iter = "@@iterator";
export const Tag = "tag" as const;

class Thing {
  constructor(c: number) {
    (this as any).ctx = c;
    (this as any).n = 1;
  }
  get [Id]() { return "id" + (this as any).n; }
  static get [Id]() { return "static"; }
  [Num]() { return "seven"; }
  [Iter]() { return "iter"; }
  bump() { return ++(this as any).n; }
}
const t: any = new Thing(4);
console.log(t[Id], (Thing as any)[Id], t[7](), t["@@iterator"](), t.bump(), t[Id], t.ctx);
console.log(Object.keys(t), Object.getOwnPropertyNames(Thing.prototype));
const got = Object.getOwnPropertyDescriptor(Thing.prototype, Id)!;
console.log(got.get!.name, got.set, got.enumerable, got.configurable, t[Num].name);

// The key names a property the constructor stores: the accessor answers.
const seen: any[] = [];
class Trap {
  constructor() { (this as any).ctx = 5; }
  get [Plain]() { return "got"; }
  set [Plain](v: any) { seen.push(v); }
  read() { return (this as any).ctx; }
}
const trap: any = new Trap();
console.log(trap.read(), trap.ctx, seen, Object.keys(trap));
class NoSetter {
  constructor() { (this as any).ctx = 5; }
  get [Plain]() { return 1; }
}
try { new NoSetter(); console.log("no error"); } catch (e: any) { console.log(e.constructor.name); }

// Fields keep the order of the text, and a repeated key its first place.
class Fields {
  a = 1;
  [Id] = "f";
  [Tag] = 2;
  b = 3;
  static [Tag] = "st";
  [Proto] = 9;
}
const f: any = new Fields();
console.log(Object.keys(f), f[Id], f.tag, (Fields as any).tag, Object.getPrototypeOf(f) === Fields.prototype);
class Again {
  tag() { return 1; }
  other() { return 2; }
  [Tag]() { return 3; }
}
console.log(Object.getOwnPropertyNames(Again.prototype), new Again().tag());

// `[K]` with these names is an ordinary member, or no member at all.
const Ctor = "constructor";
const Prototype = "prototype";
class Named { [Ctor]() { return "called"; } }
console.log((new Named() as any).constructor());
try { class Bad { static [Prototype]() {} } console.log("no error", Bad.name); } catch (e: any) { console.log(e.constructor.name); }

// Not the constant of the list: evaluated where it stands.
{
  const Id = "inner";
  class Inner { get [Id]() { return "in"; } }
  console.log(Object.getOwnPropertyNames(Inner.prototype), (new Inner() as any).inner);
}
function shadow(Id: string) {
  class S { get [Id]() { return "s"; } }
  return Object.getOwnPropertyNames(S.prototype);
}
console.log(shadow("param"));
const self = class Tag2 { static k = 1; get [Id]() { return "self"; } };
console.log((new self() as any)[Id]);
const own = class Own { static [Symbol.toPrimitive]() { return "prim"; } };
console.log(String(own));
try { early(); console.log("no error"); } catch (e: any) { console.log(e.constructor.name); }
function early() { class E { get [Late]() { return 1; } } return new E(); }
const Late = "late";
console.log((early() as any).late);
switch (Number("1")) {
  case 0:
    const InCase = "c";
    console.log(InCase);
  case 1:
    try { class W { [InCase]() {} } console.log("no error", W.name); } catch (e: any) { console.log(e.constructor.name); }
}
class Base { get [Id]() { return "base"; } }
class Sub extends Base { x = 1; get [Id]() { return "sub>" + super[Id]; } }
console.log((new Sub() as any)[Id], Object.keys(new Sub()));

// Names a member without brackets could not have, or would not keep.
const Hash = "#tag";
const Empty = "";
const Zero = "01";
const MinusZero = "-0";
const Name = "name";
const Length = "length";
class Private {
  #tag() { return "private"; }
  [Hash]() { return "public"; }
  read() { return this.#tag(); }
}
console.log((new Private() as any)["#tag"](), new Private().read());
class PrivateField { #tag = 1; [Hash] = 2; read() { return this.#tag; } }
console.log((new PrivateField() as any)["#tag"], new PrivateField().read(), Object.keys(new PrivateField()));
class StaticHash { static [Hash]() { return "static hash"; } }
console.log((StaticHash as any)["#tag"]());
class StaticEmpty { static [Empty]() { return "static empty"; } }
console.log((StaticEmpty as any)[""](), Object.getOwnPropertyNames(StaticEmpty));
class StaticName { static own() {} static [Name]() { return "n"; } static get [Length]() { return "l"; } }
console.log((StaticName as any).name(), (StaticName as any).length, Object.getOwnPropertyNames(StaticName));
class InstanceName { [Name]() { return "in"; } get [Length]() { return "il"; } }
console.log((new InstanceName() as any).name(), (new InstanceName() as any).length);

// A field defines its own property over an accessor of the parent.
class P1 { get [Zero]() { return "p"; } } class C1 extends P1 { [Zero] = 9; }
class P2 { get [Empty]() { return "p"; } } class C2 extends P2 { [Empty] = 9; }
class P3 { get [Proto]() { return "p"; } } class C3 extends P3 { [Proto] = 9; }
class P4 { get [MinusZero]() { return "p"; } } class C4 extends P4 { [MinusZero] = 9; }
class P5 { get [Plain]() { return "p"; } } class C5 extends P5 { [Plain] = 9; }
console.log((new C1() as any)["01"], (new C2() as any)[""], (new C3() as any)["__proto__"], (new C4() as any)["-0"], (new C5() as any).ctx);

// Static members keep the order of the text beside one with another key.
const other = (key: string) => key;
class Order1 { static [other("x")]() {} static [Plain]() {} }
class Order2 { static [Empty]() {} static [Plain]() {} }
class Order3 { static get [other("x")]() { return 1; } static get [Plain]() { return 2; } }
class Order4 { static [Plain]() {} static [other("x")]() {} static [Id]() {} }
class Order5 { [other("x")]() {} static [Plain]() {} [Plain]() {} }
for (const C of [Order1, Order2, Order3, Order4, Order5] as any[]) console.log(Reflect.ownKeys(C), Reflect.ownKeys(C.prototype));
