// #10821: two native-handle objects of the same family are distinct objects.
// They are not `===`, stay separate as Map/Set keys, and a WeakMap entry stored
// under one is not readable through the other.
const families: [string, () => any][] = [
  ["TextEncoder", () => new TextEncoder()],
  ["TextDecoder", () => new TextDecoder()],
  ["Headers", () => new Headers()],
  ["URL", () => new URL("http://example.test/")],
  ["URLSearchParams", () => new URLSearchParams("a=1")],
  ["AbortController", () => new AbortController()],
];
for (const [name, make] of families) {
  const a = make(), b = make();
  const wm = new WeakMap<object, string>();
  wm.set(a, "A");
  console.log(name, a === b, Object.is(a, b), a === a,
    new Map<any, number>([[a, 1], [b, 2]]).size, new Set([a, b]).size,
    wm.get(b), wm.get(a), [a].indexOf(b), [a].indexOf(a));
}
const t1 = setTimeout(() => {}, 0), t2 = setTimeout(() => {}, 0);
console.log("Timeout", t1 === t2, new Set([t1, t2]).size);
clearTimeout(t1);
clearTimeout(t2);
