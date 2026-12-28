// A property key that is an element of a `string[]`. The element is an object, a
// number or `undefined`, and ToPropertyKey applies ToPrimitive with the hint "string".
const list: string[] = ["a"];
const values: any[] = [
  { valueOf: () => 7, toString: () => "o" }, { [Symbol.toPrimitive]: (hint: string) => hint }, 7, undefined, "a",
];
class Holder { names: string[] = ["a"]; }
const holder = new Holder();
const fresh = (): any => ({ o: "to", 7: "t7", string: "ts", a: "ta" });
function read(names: string[]): unknown[] { const t = fresh(); return [t[list[0]], t[names[0]], t[holder.names[0]], t[names[5]]]; }
function write(names: string[]): string { const t = fresh(); t[names[0]] = 1; t[list[0]] += "!"; return JSON.stringify(t); }
function remove(names: string[]): string { const t = fresh(); const done = delete t[names[0]]; return done + Object.keys(t).join(); }
function has(names: string[]): boolean { return names[0] in fresh(); }
for (const value of values) {
  list[0] = value; holder.names[0] = value;
  console.log(read(list), write(list), remove(list), has(list));
}
const symbol: any = Symbol("s");
list[0] = symbol;
const keyed: any = { [symbol]: "by symbol" };
console.log(keyed[list[0]], delete keyed[list[0]], keyed[list[0]]);

// A field that is declared a string, and `message` and `name` of any object.
class Labelled { label: string = "a"; name: string = "a"; read(): unknown { return fresh()[this.label]; } drop(): boolean { return delete fresh()[this.label]; } }
class Child extends Labelled { own: number = 1; }
function store(target: { label: string | object; name: string | object }, value: any): void { target.label = value; target.name = value; }
const labelled = new Labelled(); const child = new Child();
const error: any = { message: "a", name: "a" };
for (const value of values) {
  store(labelled, value); store(child, value); error.message = value; error.name = value;
  const t = fresh();
  console.log(t[labelled.label], t[labelled.name], t[child.label], t[error.message], t[error.name], labelled.read(), labelled.drop());
  console.log(delete t[labelled.label], Object.keys(t).join(), delete t[error.message], Object.keys(t).join());
}
