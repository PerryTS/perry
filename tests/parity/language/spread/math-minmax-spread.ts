// `Math.min` and `Math.max` of a spread compare a dense array's numbers in
// place. From the first element that needs a conversion on, every element must
// be converted once, in order, also past a NaN.
const seen: string[] = [];
const box = (n: number): any => ({ valueOf: () => (seen.push(String(n)), n) });
const lists: any[] = [[], [3, 1, 2], [0, -0], [-0, 0], [NaN, 1], [1, , 3], [1, "5", null], [NaN, box(2), 9, box(4)], new Set([4, 6])];
for (const list of lists) {
  const [low, high] = [Math.min(...list), Math.max(...list)];
  console.log("minmax", low, high, Object.is(low, -0), Object.is(high, -0));
}
console.log(seen.join());
try {
  Math.max(...[1, 2n as any, box(8)]);
} catch (e) {
  console.log((e as Error).name, seen.length);
}
// The numbers before the first conversion still count.
const numbers = Array.from({ length: 1000 }, (_, i) => i - 500);
const tails: any[][] = [["7"], [box(5), "2000", box(6)], ["-2000", 3], [NaN, "1"], [undefined, box(7)], [, 1]];
for (const tail of [...tails, ["0"], [box(-0)]]) {
  const list = tails.includes(tail) ? [...numbers, ...tail] : [-0, ...tail];
  seen.length = 0;
  const [low, high] = [Math.min(...list), Math.max(...list)];
  console.log("run", low, high, Object.is(low, -0), Object.is(high, -0), seen.join());
}
// All elements are read before the first conversion, which can then change the
// array without changing the result.
const changes: [string, (list: any[]) => void][] = [
  ["shrinks", (list) => { list.length = 0; }],
  ["writes", (list) => { list[0] = 1e6; list[3] = -1e6; }],
  ["grows", (list) => { for (let i = 0; i < 100; i++) list.push(1e6, -1e6); }],
];
for (const [name, change] of changes) {
  for (const pick of ["min", "max"]) {
    const list: any[] = [9, -9, 0, "-20", box(20)];
    list[2] = { valueOf: () => (change(list), 3) };
    console.log(name, pick, pick === "min" ? Math.min(...list) : Math.max(...list), list.length);
  }
}
export {};
