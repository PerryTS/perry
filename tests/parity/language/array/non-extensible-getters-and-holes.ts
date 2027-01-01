const run = (name: string, f: () => any) => {
  try { console.log(name, f()); } catch (e: any) { console.log(name, e.name); }
};
const holes: any = new Array(20);
for (let i = 9; i < 12; i++) holes[i] = i;
Object.preventExtensions(holes);
run("shift at a hole", () => holes.shift());
const dense: any = Object.preventExtensions([1, 2, 3]);
run("shift of a dense array", () => [dense.shift(), dense.length, dense.join()].join("|"));

for (const level of [Object.freeze, Object.seal, Object.preventExtensions]) {
  const grown: any = [];
  for (let i = 0; i < 100; i++) grown.push(i);
  level(grown);
  run("setPrototypeOf", () => { Object.setPrototypeOf(grown, null); return "no error"; });
  run("Reflect.setPrototypeOf", () => Reflect.setPrototypeOf(grown, null));
  run("same prototype", () => Reflect.setPrototypeOf(grown, Array.prototype));
  run("new element", () => Reflect.defineProperty(grown, 100, { value: 1 }));
}

const list: any = [1, "old", 3];
Object.defineProperty(list, 1, { get() { return 8; }, configurable: true });
Object.defineProperty(list, 1, { writable: true });
run("element", () => JSON.stringify([list, Object.getOwnPropertyDescriptor(list, 1)]));
list.named = "old";
Object.defineProperty(list, "named", { get() { return 8; }, configurable: true });
Object.defineProperty(list, "named", { writable: false });
run("named", () => String(list.named) + ("named" in list));
Object.defineProperty(list, 2, { writable: false });
run("still data", () => list[2]);

const like: any = { length: 4, 0: "a", 2: "c", [Symbol.isConcatSpreadable]: true };
const joined = ([] as any[]).concat(like, [5]);
run("concat", () => [1 in joined, 2 in joined, 3 in joined, joined.length, joined[4]].join());
