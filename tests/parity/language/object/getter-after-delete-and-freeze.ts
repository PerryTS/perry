const make = (): any => ({
  store: 7,
  get a() { return this.store; },
  set a(v) { this.store = v; },
  b: 1,
  c: 2,
});
const levels: [string, (o: any) => any][] = [
  ["freeze", Object.freeze],
  ["seal", Object.seal],
  ["preventExtensions", Object.preventExtensions],
  ["enumerable", (o) => Object.defineProperty(o, "a", { enumerable: false })],
  ["configurable", (o) => Object.defineProperty(o, "a", { configurable: false })],
];
for (const [name, apply] of levels) {
  const o = make();
  delete o.b;
  apply(o);
  const { a } = o;
  const key: string = "a";
  console.log(name, o.a, o[key], a, Object.create(o).a, Reflect.get(o, "a"), "a" in o, o.c);
  console.log(name, JSON.stringify(o), Object.entries(o).join(";"));
  try { o.a = 9; } catch (e: any) { console.log(e.name); }
  console.log(name, o.a);
}
const read = (o: any) => o.a;
const plain = make();
const frozen = make();
delete plain.b;
delete frozen.b;
Object.freeze(frozen);
for (let i = 0; i < 3; i++) console.log(read(plain), read(frozen), read(make()));
