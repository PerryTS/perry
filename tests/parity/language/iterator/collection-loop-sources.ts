// What a loop without a declared type may read of a Map or a Set itself, by what
// the collection carries, and collections that shrink while the loop runs.
const log = (name: string, ...values: any[]) => console.log(name, JSON.stringify(values));

function items(source: any): any[] {
  const seen: any[] = [];
  for (const item of source) seen.push(item);
  return seen;
}
function pairs(source: any): any[] {
  const seen: any[] = [];
  for (const [key, value] of source) seen.push(key, value);
  return seen;
}
const both = (name: string, source: any) => log(name, items(source), pairs(source));
const map = (count: number): any => new Map(Array.from({ length: count }, (_, i) => [i, `v${i}`]));
const set = (count: number): any => new Set(Array.from({ length: count }, (_, i) => `s${i}`));

for (const count of [0, 1, 3, 8, 9, 40]) {
  both(`map ${count}`, map(count));
  both(`set ${count}`, set(count));
}

// Members of another collection.
const inner = set(2);
const outer: any = new Set([inner, map(2)]);
log("members", ...items(outer).map(items), items(inner), outer.has(inner));

// Own properties and prototypes that leave the iterator alone.
const named = map(2);
named.label = "own";
Object.defineProperty(named, "hidden", { value: 1 });
both("named", named);
both("symbol", Object.assign(set(2), { [Symbol("other")]: 1 }));
both("frozen", Object.freeze(map(2)));
both("sealed", Object.seal(set(2)));
both("fixed", Object.preventExtensions(map(2)));
both("relinked", Object.setPrototypeOf(map(2), Object.create(Map.prototype)));

// The ones that replace it.
const replaced = () => ["ab", "cd"].values();
both("own", Object.assign(map(2), { [Symbol.iterator]: replaced }));
both("getter", Object.defineProperty(set(2), Symbol.iterator, { get: () => replaced }));
both("prototype", Object.setPrototypeOf(map(2), Object.create(Map.prototype, { [Symbol.iterator]: { value: replaced } })));
class Plain extends Map<any, any> {}
class Own extends Set<any> {
  [Symbol.iterator](): any {
    return replaced();
  }
}
both("subclass", new Plain([[1, 2]]));
both("subclass own", new Own([1, 2]));
both("constructed", Reflect.construct(Set, [["ef", "gh"]], Own));
both("entries only", Object.assign(map(1), { entries: replaced, values: replaced }));

// Bodies that shrink the collection behind, at and in front of the loop.
function shrink(source: any, visit: (item: any, step: number) => void) {
  const seen: any[] = [];
  let step = 0;
  for (const item of source) {
    seen.push(Array.isArray(item) ? item[0] : item);
    visit(item, step++);
  }
  return [seen.length, seen.slice(-6), source.size];
}
for (const make of [map, set]) {
  const key = (source: any, i: number) => (source.has(i) || make === map ? i : `s${i}`);
  let source = make(100);
  log("behind", ...shrink(source, (_, step) => {
    for (let i = 0; i <= step; i++) source.delete(key(source, i));
  }));
  source = make(100);
  log("ahead", ...shrink(source, (_, step) => {
    for (let i = step + 1; i < step + 4; i++) source.delete(key(source, i));
  }));
  source = make(100);
  log("all but one", ...shrink(source, (_, step) => {
    if (step === 50) for (let i = 0; i < 99; i++) source.delete(key(source, i));
  }));
  source = make(100);
  log("refilled", ...shrink(source, (_, step) => {
    if (step !== 60) return;
    source.clear();
    for (let i = 200; i < 203; i++) make === map ? source.set(i, "new") : source.add(i);
  }));
  source = make(100);
  log("emptied", ...shrink(source, (_, step) => step === 10 && source.clear()));
}
