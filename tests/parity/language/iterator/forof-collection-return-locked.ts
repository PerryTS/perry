// A for-of over a value typed Map, Set or string makes no iterator, so an
// early exit has nothing to call `return` on: the three iterator prototypes
// refuse one, as the array iterator's does, and the store is where the program
// learns it. Node takes the member and calls it.
type Row = [string, any, () => void];
let closes = 0;
const close = function () { closes++; return {}; };
const map: Map<string, number> = new Map([["a", 1], ["b", 2]]);
const set: Set<string> = new Set(["a", "b"]);
const text: string = ["a", "b"].join("");
const rows: Row[] = [
  ["map", Object.getPrototypeOf(map.entries()), () => { for (const x of map) break; }],
  ["set", Object.getPrototypeOf(set.values()), () => { for (const x of set) break; }],
  ["string", Object.getPrototypeOf(text[Symbol.iterator]()), () => { for (const x of text) break; }],
  ["array", Object.getPrototypeOf([1][Symbol.iterator]()), () => { for (const x of [1, 2]) break; }],
];
const computed = ["re", "turn"].join("");
const data = { value: close, writable: true, configurable: true };
const ways: [string, (p: any) => any][] = [
  ["assign", (p) => { p.return = close; }],
  ["computed", (p) => { p[computed] = close; }],
  ["defineProperty", (p) => { Object.defineProperty(p, "return", data); }],
  ["accessor", (p) => { Object.defineProperty(p, "return", { get: () => close, configurable: true }); }],
  ["defineProperties", (p) => { Object.defineProperties(p, { return: data }); }],
  ["Object.assign", (p) => { Object.assign(p, { return: close }); }],
  ["__defineGetter__", (p) => { p.__defineGetter__("return", () => close); }],
  ["__defineSetter__", (p) => { p.__defineSetter__("return", () => {}); }],
  ["Reflect.set", (p) => Reflect.set(p, "return", close)],
  ["Reflect.defineProperty", (p) => Reflect.defineProperty(p, "return", data)],
];
for (const [name, proto, loop] of rows) {
  for (const [how, add] of ways) {
    let result: string;
    try { result = String(add(proto)); } catch (e) { result = (e as Error).name + ": " + (e as Error).message; }
    loop();
    console.log(name, how, "|", result, "|", "return" in proto, closes);
  }
}
