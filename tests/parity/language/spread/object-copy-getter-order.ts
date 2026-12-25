// The getters of a copied source run in [[OwnPropertyKeys]] order: array indices ascending, other
// strings, symbols. A leading spread, a spread after a key and Object.assign have a copy loop each.
const log: string[] = [];
const s = Symbol("s");
const source = (): any => {
  const o: any = { get b() { log.push("b"); return "b"; } };
  for (const key of ["10", "2", "a", "01", s, "4294967295", "4294967294"] as any[]) {
    Object.defineProperty(o, key, { enumerable: true, configurable: true, get() { log.push(String(key)); return key; } });
  }
  o.data = 1;
  o[1] = "one";
  Object.defineProperty(o, "0", { enumerable: false, get() { log.push("hidden"); return 0; } });
  return o;
};
// The first getter to throw is the first in that order, and a getter can remove a later key.
const throwing = (): any => ({ get b() { throw new Error("b"); }, get 5() { throw new Error("5"); }, get 1() { delete this[3]; return 1; }, 3: 3 });
const removing = (): any => ({ get b() { return "b"; }, 3: 3, get 1() { delete this[3]; return 1; } });
const forms: [string, (o: any) => any][] = [
  ["leading", (o) => ({ ...o })],
  ["after a key", (o) => ({ head: 1, ...o })],
  ["assign", (o) => Object.assign({}, o)],
];
for (const [name, form] of forms) {
  log.length = 0;
  const result = form(source());
  console.log(name, "|", log.join(), "|", Reflect.ownKeys(result).map(String).join());
  console.log(name, JSON.stringify(form(removing())));
  try {
    form(throwing());
    console.log(name, "no error");
  } catch (e) {
    console.log(name, (e as Error).message);
  }
}
