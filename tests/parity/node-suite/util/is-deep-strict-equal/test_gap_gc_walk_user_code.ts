// parity-env: PERRY_GC_MOVING_LOOP_POLLS=1 PERRY_GC_SCHEDULE_SEED=17628 PERRY_GC_SCHEDULE_RATE=1 PERRY_GC_SCHEDULE_ALLOC_KB=0 PERRY_GC_PROTECT_FROMSPACE=1 PERRY_GC_VERIFY_EVACUATION=1
// Every read of the deep comparisons runs user code that allocates, so each
// object, key list and member they hold can move between two reads.
import * as util from "node:util";
import assert from "node:assert";

let sink: any;
const churn = () => { for (let i = 0; i < 4; i++) sink = { i, pad: ["x" + i, { i }] }; };
const getters = (props: any) => {
  const o: any = {};
  for (const key of Object.keys(props)) {
    Object.defineProperty(o, key, { enumerable: true, get() { churn(); return props[key]; } });
  }
  return o;
};
const trapped = (target: any) => new Proxy(target, {
  get(t, key, r) { churn(); return Reflect.get(t, key, r); },
  ownKeys(t) { churn(); return Reflect.ownKeys(t); },
  getOwnPropertyDescriptor(t, key) { churn(); return Reflect.getOwnPropertyDescriptor(t, key); },
});
const items = (n: number, make: (i: number) => any) => Array.from({ length: n }, (_, i) => make(i));
const leaf = (i: number) => getters({ name: "leaf " + i, list: ["a" + i] });
const error = (i: number) => Object.assign(new Error("e" + i, { cause: leaf(i) }), { extra: leaf(i) });
const accessors = () => {
  const list: any = items(3, (i) => "item " + i);
  Object.defineProperty(list, 2, { enumerable: true, get() { churn(); return "item 2"; } });
  list.named = leaf(1);
  return list;
};

const makers: [string, () => any][] = [
  ["getters", () => leaf(1)],
  ["nested getters", () => getters({ a: leaf(1), b: getters({ c: leaf(2) }) })],
  ["array", () => items(4, leaf)],
  ["array with accessors", accessors],
  ["sparse array", () => { const list: any[] = items(4, leaf); list[9] = leaf(9); return list; }],
  ["proxied object", () => trapped({ a: leaf(1), b: "text " + 1 })],
  ["proxied array", () => trapped(items(4, leaf))],
  ["set", () => new Set(items(3, leaf))],
  ["set of sets", () => new Set(items(3, (i) => new Set([leaf(i), "s" + i])))],
  ["map", () => new Map(items(3, (i) => ["key " + i, leaf(i)]))],
  ["map with object keys", () => new Map(items(3, (i) => [leaf(i), leaf(i + 1)]))],
  ["errors", () => items(3, error)],
  ["symbols", () => ({ [Symbol.iterator]: leaf(1), [Symbol.toStringTag]: "Tag" })],
  ["tag getter", () => ({ get [Symbol.toStringTag]() { churn(); return "T" + 1; }, a: leaf(1) })],
];
const reversed = (value: any) =>
  value instanceof Set ? new Set([...value].reverse())
    : value instanceof Map ? new Map([...value].reverse())
      : value;
const passes = (run: () => void) => { try { run(); return "y"; } catch (e: any) { return e.code === "ERR_ASSERTION" ? "n" : e.name; } };

for (const [name, make] of makers) {
  const row = [make(), reversed(make()), { other: leaf(1) }].map((right) => [
    util.isDeepStrictEqual(make(), right) ? "y" : "n",
    passes(() => assert.deepStrictEqual(make(), right)),
    passes(() => assert.deepEqual(make(), right)),
    passes(() => assert.partialDeepStrictEqual(make(), right)),
  ].join(""));
  console.log(name + ":", row.join(" "));
}
