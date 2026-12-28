// A named property of an array can be a getter: it runs after the elements are read, and what it
// adds, deletes or changes counts for the keys that follow, as for any other source.
const a = Symbol("a"), b = Symbol("b"), c = Symbol("c");
const forms: [string, (o: any) => any][] = [
  ["leading", (o) => ({ ...o })],
  ["after a key", (o) => ({ head: 1, ...o })],
  ["assign", (o) => Object.assign({}, o)],
];
const source = (): any => {
  const o: any = ["zero", "one", , "three"];
  o.first = 1;
  Object.defineProperty(o, "getter", { enumerable: true, configurable: true, get() {
    o[0] = "changed";
    o.first = "changed";
    delete o.deleted;
    o.last = "changed";
    delete o[a];
    o[c] = "added";
    return "got";
  } });
  o.deleted = 1;
  o.last = 1;
  o[a] = 1;
  o[b] = 2;
  return o;
};
for (const [name, copy] of forms) {
  const result = copy(source());
  console.log(name, Reflect.ownKeys(result).map((key) => `${String(key)}=${String(result[key])}`).join());
}
