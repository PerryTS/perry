// `length` and `name` are the first own keys of a class, also when a static
// method or accessor of the class body takes one of them.
const key = (name: string) => name;
const names = (C: any) => console.log(Object.getOwnPropertyNames(C).join());

class Getter { static a() {} static get name() { return "n"; } }
class Method { static a() {} static length() {} static name() {} }
class Both { static get length() { return 7; } static b() {} static set name(v) {} }
class Evaluated { static a() {} static get [key("name")]() { return "n"; } static [key("length")]() {} }
class Child extends Getter { static get length() { return 3; } }
names(Getter); names(Method); names(Both); names(Evaluated); names(Child);
console.log((Getter as any).name, typeof Method.length, Both.length, Both.name, (Evaluated as any).name, Child.length, Child.name);

const make = (n: number) => class { static a() { return n; } static get name() { return "made" + n; } static length() {} };
for (const C of [make(1), make(2), make(3)]) { names(C); console.log((C as any).name, C.a()); }

delete (Getter as any).name;
names(Getter);
Object.defineProperty(Getter, "name", { value: "again", configurable: true });
names(Getter);
