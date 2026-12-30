// A negative depth names the value alone; an empty container has nothing to hide.
import { inspect } from "node:util";

class Thing {
  field = 1;
}
const values: [string, unknown][] = [
  ["object", { a: 1 }],
  ["instance", new Thing()],
  ["array", [1]],
  ["map", new Map([[1, 2]])],
  ["set", new Set([1])],
  ["bytes", new Uint8Array(2)],
  ["function props", Object.assign(() => 1, { a: 1 })],
  ["string", "text"],
  ["empty array", []],
  ["empty map", new Map()],
  ["empty set", new Set()],
  ["array with a key", Object.assign([], { a: 1 })],
  ["empty map with a key", Object.assign(new Map(), { a: 1 })],
  ["empty set with a key", Object.assign(new Set(), { a: 1 })],
  ["empty map with a symbol", Object.assign(new Map(), { [Symbol("s")]: 1 })],
  ["empty map with a hidden key", Object.defineProperty(new Map(), "a", { value: 1 })],
  ["empty set with a hidden key", Object.defineProperty(new Set(), "a", { value: 1 })],
];
for (const [name, value] of values) {
  console.log(name, inspect(value, { depth: -1 }), inspect({ value }, { depth: 0 }));
}
for (const [name, value] of values.filter(([name]) => name.startsWith("empty"))) {
  console.log(name, inspect({ value }, { depth: 0, showHidden: true }));
}
const labelled: any = new Map();
labelled.label = "x";
console.log({ a: { b: { c: labelled } } }, { a: { b: { c: new Map() } } });
console.log(inspect({ a: { b: { c: 1 } } }, { depth: 1.5 }), inspect({ a: { b: 1 } }, { depth: null }));
console.log(inspect({ a: [], b: [[]], c: [[[]]] }, { depth: 1 }));
console.dir({ a: { b: 1 } }, { depth: -1 });

class Hook {
  [inspect.custom](depth: number) {
    return `depth ${depth}`;
  }
}
console.log(inspect(new Hook(), { depth: -1 }), inspect({ a: new Hook() }, { depth: 0 }));
