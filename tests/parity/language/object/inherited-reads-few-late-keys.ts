// Inherited reads from a prototype that got at most five keys after its birth:
// its key list is short, and most of the values are outside its inline slots.
const read = (o: any) =>
  [o.k0, o.k1, o.k2, o.k3, o.k4, o.nope].map((v) => (typeof v === "function" ? "fn" : String(v))).join(" ");
const show = (label: string, o: any) => {
  let last = "";
  for (let i = 0; i < 3; i++) last = read(o);
  console.log(label, last);
};
const define = (o: any, k: string, d: PropertyDescriptor) =>
  Object.defineProperty(o, k, { configurable: true, enumerable: true, ...d });

class A { a = 1; }
function F(this: any) { this.f = 1; }
const literal = {};
const kinds: [string, () => any, any][] = [
  ["class", () => new A(), A.prototype],
  ["function", () => new (F as any)(), F.prototype],
  ["create", () => Object.create(literal), literal],
];
for (const [name, birth, holder] of kinds) {
  const o = birth();
  for (let i = 0; i < 5; i++) {
    holder["k" + i] = name + i;
    show(name + " +" + i, o);
  }
  holder.k4 = undefined;
  show(name + " stored undefined", o);
  holder.k4 = { toString: () => "object" };
  show(name + " object", o);
  for (let round = 0; round < 3; round++) {
    delete holder.k3;
    show(name + " deleted", o);
    holder.k3 = "back" + round;
    show(name + " added again", o);
  }
  delete holder.k0;
  show(name + " first deleted", o);
  delete holder.k1;
  show(name + " second deleted", o);
  holder.k0 = "new0";
  show(name + " first added again", o);
  define(holder, "k4", { get() { return "got"; } });
  show(name + " getter", o);
  define(holder, "k4", { value: "data", writable: false });
  show(name + " read-only", o);
  define(holder, "k4", { value: "writable", writable: true });
  show(name + " writable", o);
  Object.freeze(holder);
  show(name + " frozen", o);
}
