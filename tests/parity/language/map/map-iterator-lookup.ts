// A for-of over a Map or a Set, a spread and Array.from use the Symbol.iterator
// it resolves to: an own one, a getter's result, one on a prototype between the
// collection and Map.prototype, or a subclass's. A key of another name, an own
// entries() or values() included, changes nothing.
//
// The program assigns no Symbol.iterator to a collection: such a write alone
// sends every loop through the general lookup.
const text = (items: Iterable<any>): string => [...items].map(String).join(" ");
const uses: [string, (c: any) => string][] = [
  ["for-of", (c) => {
    const out: any[] = [];
    for (const item of c) out.push(item);
    return text(out);
  }],
  ["spread", (c) => text([...c])],
  ["Array.from", (c) => text(Array.from(c))],
];
const typed = (m: Map<any, any>, s: Set<any>): string => {
  const out: any[] = [];
  for (const e of m) out.push(e);
  for (const e of s) out.push(e);
  return text(out);
};

const log: string[] = [];
const custom = function* (): any {
  yield "custom";
};
const define = (target: object, descriptor: PropertyDescriptor): any =>
  Object.defineProperty(target, Symbol.iterator, { configurable: true, ...descriptor });
const getter = { get: () => { log.push("get"); return custom; } };

class PlainMap extends Map<any, any> {}
class PlainSet extends Set<any> {}
class CustomMap extends Map<any, any> { [Symbol.iterator](): any { return custom(); } }
class CustomSet extends Set<any> { [Symbol.iterator](): any { return custom(); } }
class LeafMap extends CustomMap {}
class LeafSet extends CustomSet {}

const each = (change: (c: any, proto: object) => void) => (): [any, any] => {
  const m: any = new Map([["k", 1], ["l", 2]]);
  const s: any = new Set(["e", "f"]);
  change(m, Map.prototype);
  change(s, Set.prototype);
  return [m, s];
};
const instance = (M: any, S: any) => (): [any, any] => {
  const [m, s] = [new M([["k", 1]]), new S(["e"])];
  m.note = s.note = 1;
  return [m, s];
};
const cases: [string, () => [any, any]][] = [
  ["plain", each(() => {})],
  ["unrelated property", each((c) => { c.note = 1; })],
  ["unrelated symbol", each((c) => { c[Symbol("note")] = 1; })],
  ["own entries and values", each((c) => { c.entries = c.values = custom; })],
  ["own iterator", each((c) => { define(c, { value: custom }); })],
  ["own iterator beside another key", each((c) => { c.note = 1; define(c, { value: custom }); })],
  ["own getter beside another key", each((c) => { c.note = 1; define(c, getter); })],
  ["prototype between", each((c, proto) => { Object.setPrototypeOf(c, Object.create(proto)); })],
  ["iterator on the prototype between", each((c, proto) => {
    c.note = 1;
    Object.setPrototypeOf(c, define(Object.create(proto), { value: custom }));
  })],
  ["getter on the prototype between", each((c, proto) => {
    Object.setPrototypeOf(c, define(Object.create(proto), getter));
  })],
  ["subclass", instance(PlainMap, PlainSet)],
  ["iterator of the subclass", instance(CustomMap, CustomSet)],
  ["iterator of the parent class", instance(LeafMap, LeafSet)],
];
for (const [name, make] of cases) {
  const [m, s] = make();
  for (const [use, run] of uses) console.log(`${name}: ${use}`, run(m), "|", run(s));
  console.log(`${name}: typed for-of`, typed(m, s), log.splice(0).length);
}
