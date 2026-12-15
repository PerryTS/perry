// Element reads of module-level typed arrays (read behind their TDZ check
// when a function can run before the declaration) and `read || n` under
// `+` and `<`: ToNumber of an out-of-range read is NaN, `||` keeps a truthy
// element and replaces 0 / undefined, and an early call still throws.
function early(i: number): number {
  return costs[i] + paths[i + 1];
}
try {
  console.log("early", early(0));
} catch (e) {
  console.log("early threw", (e as Error).name);
}
const costs = new Uint8Array([3, 0, 7, 250]);
const paths = new Uint32Array([10, 20, 30, 40]);
const lits = new Uint16Array([0, 5, 9]);
function path(i: number, len: number): number {
  return costs[len] + paths[i + len];
}
function lit(i: number, j: number): number {
  return (lits[i] || 12) + paths[j];
}
function litLess(i: number, j: number): boolean {
  return (lits[i] || 12) < paths[j];
}
function litLocal(i: number, d: number): number {
  return (costs[i] || d) + costs[i + 1];
}
for (const [i, len] of [[0, 1], [1, 2], [2, 2], [0, 9], [-1, 1]]) console.log("path", i, len, path(i, len));
for (const [i, j] of [[0, 0], [1, 1], [2, 3], [7, 1], [1, 9]]) console.log("lit", i, j, lit(i, j), litLess(i, j));
for (const [i, d] of [[0, 4], [1, 4], [3, 4], [9, 4], [3, 0]]) console.log("local", i, d, litLocal(i, d));
console.log("value", costs[9], costs[9] || "s", (lits[0] || 12) + "", typeof (costs[9] || 1));
