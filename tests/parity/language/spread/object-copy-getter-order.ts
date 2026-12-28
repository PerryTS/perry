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
// The symbols are listed before the first getter runs: one a getter adds is not copied, one it
// deletes is skipped. Each symbol is reachable only from the source, and the getters allocate.
const churn = () => { const kept: any[] = []; for (let i = 0; i < 300; i++) kept.push({ i, text: "t" + i }); return kept.length; };
const own = (o: any, name: string): any => Object.getOwnPropertySymbols(o).find((key) => key.description === name);
const changing = (listed: string[], change: (o: any) => void): any => {
  const o: any = { get key() { change(this); return churn(); } };
  for (const name of listed) o[Symbol(name)] = name + "!";
  return o;
};
const symbolSources: [string, () => any][] = [
  ["adds to none", () => changing([], (o) => { o[Symbol("new")] = 1; })],
  ["adds to two", () => changing(["x", "y"], (o) => { o[Symbol("new")] = 1; })],
  ["deletes one of two", () => changing(["x", "y"], (o) => { delete o[own(o, "x")]; })],
  ["deletes the only one", () => changing(["x"], (o) => { delete o[own(o, "x")]; })],
  ["deletes one and adds", () => changing(["x", "y"], (o) => { delete o[own(o, "x")]; o[Symbol("new")] = 1; })],
  ["changes nothing", () => changing(["x", "y"], () => {})],
  ["symbol getter", () => {
    const o = changing([], () => {});
    Object.defineProperty(o, Symbol("first"), { enumerable: true, get() { delete this[own(this, "x")]; this[Symbol("new")] = 1; return churn(); } });
    for (const name of ["x", "y", "z"]) o[Symbol(name)] = name + "!";
    return o;
  }],
];
const entries = (o: any): string => Reflect.ownKeys(o).map((key) => String(key) + "=" + String(o[key])).join();
const forms: [string, (o: any) => any][] = [
  ["leading", (o) => ({ ...o })],
  ["after a key", (o) => ({ head: 1, ...o })],
  ["assign", (o) => Object.assign({}, o)],
];
for (const [name, form] of forms) {
  log.length = 0;
  const result = form(source());
  console.log(name, "|", log.join(), "|", entries(result));
  console.log(name, JSON.stringify(form(removing())));
  try {
    form(throwing());
    console.log(name, "no error");
  } catch (e) {
    console.log(name, (e as Error).message);
  }
  for (const [change, make] of symbolSources) {
    console.log(name, "|", change, "|", entries(form(make())));
  }
}
