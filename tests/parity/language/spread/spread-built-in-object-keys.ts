// A Date, an Error, a Map, a Set or a Promise can have properties of its own. A copy takes all of
// them in [[OwnPropertyKeys]] order: array indices ascending, other strings, symbols. The lists of
// keys use the same order. Each getter allocates, so a collection can move the source and its keys.
import fs from "node:fs";
class Failure extends Error { code = "E"; }
class Cache extends Map { name = "cache"; }
const missing = (): any => { try { fs.statSync("/no/such/file"); } catch (e) { return e; } };
const kinds: [string, () => any][] = [
  ["Date", () => new Date(0)],
  ["Error", () => new Error("e")],
  ["Error subclass", () => new Failure("e")],
  ["Error with a cause", () => new Error("e", { cause: 1 })],
  ["fs error", missing],
  ["Map", () => new Map([[1, 2]])],
  ["Map subclass", () => new Cache()],
  ["Set", () => new Set([1])],
  ["Promise", () => Promise.resolve(1)],
];
const copies: [string, (o: any) => any][] = [
  ["leading", (o) => ({ ...o })],
  ["after a key", (o) => ({ head: 1, ...o })],
  ["assign", (o) => Object.assign({}, o)],
  ["rest", (o) => { const { none, ...rest } = o; return rest; }],
];
const churn = (): number => { const kept: any[] = []; for (let i = 0; i < 100; i++) kept.push({ i, text: "t" + i }); return kept.length; };
const accessor = (o: any, key: any, get: () => any): void => { Object.defineProperty(o, key, { enumerable: true, configurable: true, get }); };
const show = (o: any): string => Reflect.ownKeys(o).map((key) => String(key) + "=" + String(o[key])).join();
const strings = (o: any): string => { const keys: string[] = []; for (const key in o) keys.push(key); return keys.join(); };
for (const [kind, make] of kinds) {
  const data = make();
  data.b = 1; data[Symbol("s")] = 2; data[10] = 3; data["01"] = 4; data[2] = 5;
  Object.defineProperty(data, "hidden", { value: 6, enumerable: false });
  Object.defineProperty(data, Symbol("hidden"), { value: 7, enumerable: false });
  for (const [form, copy] of copies) {
    console.log(kind, "|", form, "|", show(copy(data)));
    const log: string[] = [];
    const getters = make();
    for (const key of ["b", "10", "2", Symbol("s")]) accessor(getters, key, () => { log.push(String(key)); return churn(); });
    copy(getters);
    const changing = make();
    changing[Symbol("first")] = 1;
    accessor(changing, "a", () => { delete changing.b; changing[Symbol("new")] = 1; return churn(); });
    changing.b = 1;
    console.log(kind, "|", form, "|", log.join(), "|", show(copy(changing)));
  }
  console.log(kind, "| keys |", Object.keys(data).join(), "|", strings(data), "|", Object.entries(data).map(([key]) => key).join());
  console.log(kind, "| all keys |", Reflect.ownKeys(data).map(String).join(), "|", Object.getOwnPropertyNames(data).join());
  // Getters and values take one order, the order in which they were created.
  const mixed = make();
  accessor(mixed, "m", () => 1);
  mixed.n = 2;
  accessor(mixed, "k", () => 3);
  mixed.j = 4;
  console.log(kind, "| mixed |", Object.keys(mixed).join(), "|", Reflect.ownKeys(mixed).join(), "|", show({ ...mixed }), "|", show(Object.assign({}, mixed)));
}
// A getter gets the source itself as `this`, and an index that comes later still goes first.
for (const [kind, make] of kinds) {
  const source = make();
  source.code = 1;
  source[1] = "one"; source.x = "x"; source[0] = "zero";
  console.log(kind, "| indices |", show({ ...source }), "|", show(Object.assign({}, source)));
  const seen: boolean[] = [];
  for (const key of ["text", Symbol("tag")]) {
    const o = make();
    o.code = 1;
    Object.defineProperty(o, key, { enumerable: true, get() { seen.push(this === o); return 2; } });
    for (const [, copy] of copies) seen.push(copy(o)[key] === 2);
  }
  console.log(kind, "| this |", seen.join());
}
// A setter of the target can change the source: a deleted key is not copied, a changed value is.
for (const [kind, make] of kinds) {
  const source = make();
  source.a = 1; source.b = 2; source.c = 3; source.d = 4;
  const log: string[] = [];
  const target: any = { set a(v: any) { log.push("a" + v); delete source.b; source.d = churn(); source.e = 5; } };
  Object.assign(target, source);
  Object.defineProperty(target, "c", { enumerable: true, configurable: true, set(v) { log.push("c" + v); Object.defineProperty(source, "d", { enumerable: false }); } });
  delete target.d;
  Object.assign(target, source);
  console.log(kind, "| setter |", log.join(), "|", Object.keys(target).join(), "|", target.d, target.e);
}
// A value stored on a builtin slot of an Error keeps the slot hidden; a new `cause` is a property.
const slots: [string, any][] = [["message", new Error("e")], ["stack", new Error("e")], ["cause", new Error("e")]];
for (const [slot, error] of slots) {
  error[slot] = "changed";
  error.code = 1;
  console.log("slot |", slot, "|", show({ ...error }), "|", show(Object.assign({}, error)));
}
const logged: any = missing();
logged[1] = "added";
console.log(JSON.stringify(logged), JSON.stringify({ ...logged }));
