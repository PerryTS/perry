// Every evaluation of an object literal makes new function objects, whether a
// method captures something or not.
const make = () => ({
  m() { return 1; },
  *g() { yield 1; },
  async a() { return 1; },
  async *ag() { yield 1; },
  ["comp" + "uted"]() { return 1; },
  "quoted name"() { return 1; },
  7() { return 1; },
  self() { return this; },
  get acc() { return 1; },
});
const a: any = make(), b: any = make();
for (const key of Object.keys(a)) {
  if (key !== "acc") console.log(key, a[key] === b[key], a[key] === a[key], a[key].name, a[key].length);
}
const getter = (o: any) => Object.getOwnPropertyDescriptor(o, "acc")!.get;
console.log("getter", getter(a) === getter(b));
console.log("prototype", a.g.prototype === b.g.prototype, a.ag.prototype === b.ag.prototype);

// What one object does to its method stays there.
console.log(delete a.m.name, Object.hasOwn(a.m, "name"), Object.hasOwn(b.m, "name"), Object.hasOwn(make().m, "name"));
b.m.tag = "b";
console.log(a.m.tag, make().m.tag as any);
const notes = new WeakMap<object, string>([[a.m, "a"]]);
console.log(notes.get(a.m), notes.get(b.m));
Object.setPrototypeOf(a.m, b.m);
console.log(Object.getPrototypeOf(a.m) === b.m);
Object.freeze(a.g);
console.log(Object.isFrozen(a.g), Object.isFrozen(b.g));

function closed(x: number) { return { x, only() { return 2; } }; }
console.log("closed", closed(1).only === closed(1).only, closed(3).only());
const seen = new Set<unknown>();
for (let i = 0; i < 3; i++) seen.add({ m() { return 1; } }.m);
let n = 0;
while (seen.add({ m() { return 1; } }.m) && ++n < 3);
do seen.add({ m() { return 1; } }.m); while (++n < 6);
class Field { api = { m() { return 1; } }; static shared = { m() { return 1; } }; }
console.log("loops", seen.size, new Field().api.m === new Field().api.m, Field.shared.m === Field.shared.m);
const spread = () => ({ ...{ x: 1 }, m() { return 1; } });
console.log("spread", spread().m === spread().m);

// A literal evaluated once has one function object.
const once = { m() { return 1; } };
const read = () => once.m;
console.log("once", read() === read(), once.m === once.m, once.m());
