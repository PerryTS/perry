// `sorted` orders the text of the entries, keys as they are printed.
import { formatWithOptions, inspect } from "node:util";

const mixed: any = { b: 1, a: 2, "a-b": 3, B: 4, 10: 5, 9: 6, [Symbol("s")]: 7, [Symbol("a")]: 8 };
console.log(inspect(mixed, { sorted: true }));
console.log(inspect({ z: mixed, y: [3, 1, 2], x: { d: 1, c: 2 } }, { sorted: true }));
console.log(inspect(new Set(["b", "a", 10, 9]), { sorted: true }));
console.log(inspect(new Map<any, any>([["b", 1], ["a", 2], [3, { d: 1, c: 2 }]]), { sorted: true }));
const list: any = [3, 1, 2];
list.b = 1;
list.a = 2;
console.log(inspect(list, { sorted: true }), inspect(list, { sorted: true, showHidden: true }));
const fn = Object.assign(function named() {}, { b: 1, a: 2 });
console.log(inspect(fn, { sorted: true }));
console.log(inspect({ "\u{1F600}": 1, "\uFF5E": 2 }, { sorted: true }));

const backwards = (left: string, right: string) => (left < right ? 1 : left > right ? -1 : 0);
console.log(inspect(mixed, { sorted: backwards }));
console.log(inspect({ a: { c: 1, d: 2 }, b: new Set([1, 2, 3]) }, { sorted: backwards }));
console.log(formatWithOptions({ sorted: backwards }, "%O", { a: 1, b: 2 }));
const seen: string[] = [];
inspect({ b: 1, a: "x" }, { sorted: (left: string, right: string) => (seen.push(left, right), 0) });
console.log(seen.sort());
try {
  inspect({ a: 1, b: 2 }, { sorted: () => { throw new Error("compare"); } });
} catch (error) {
  console.log((error as Error).message);
}
try {
  inspect({ a: 1, b: 2 }, { sorted: 1 as any });
} catch (error) {
  console.log((error as Error).name);
}
console.log(inspect({ b: 1, a: 2 }, { sorted: false }), inspect({ b: 1, a: 2 }));

const anyConsole: any = console;
for (const sorted of [() => 0, backwards, true, false] as any[]) {
  console.dir({ m: 1, z: 2, a: 3 }, { sorted });
  anyConsole.dir({ m: 1, z: { b: 1, c: 2 }, a: 3 }, { sorted, customInspect: true });
}
try {
  console.dir({ a: 1, b: 2 }, { sorted: () => { throw new Error("compare"); } } as any);
} catch (error) {
  console.log((error as Error).message);
}
class Shown {
  [inspect.custom](_depth: number, options: any) {
    return typeof options.sorted;
  }
}
console.dir([new Shown()], { sorted: backwards, customInspect: true } as any);

// A hook that replaces the comparison function does not change the rest.
const replaced: any = { sorted: backwards };
const replaces = { [inspect.custom]: () => ((replaced.sorted = false), "hook") };
console.log(inspect({ a: replaces, b: { x: 1, y: 2 }, c: 1 }, replaced), replaced.sorted);
replaced.sorted = backwards;
console.log(formatWithOptions(replaced, "%O", { a: replaces, b: { x: 1, y: 2 }, c: 1 }));
inspect.defaultOptions.sorted = backwards;
const replacesDefault = { [inspect.custom]: () => ((inspect.defaultOptions.sorted = false), "hook") };
console.log(inspect({ a: replacesDefault, b: { x: 1, y: 2 }, c: 1 }), inspect({ a: 1, b: 2 }));

inspect.defaultOptions.sorted = true;
console.log(inspect({ b: 1, a: 2 }));

// An option getter that replaces the function of the defaults comes too late.
inspect.defaultOptions.sorted = backwards;
const late: any = { get breakLength() { return (inspect.defaultOptions.sorted = false), 80; } };
console.log(inspect({ a: 1, b: 2 }, late), inspect({ b: 1, a: 2 }));
