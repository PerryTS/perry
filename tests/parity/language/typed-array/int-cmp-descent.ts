// R-INT-CMP-U8 in a tree descent: the compare decides which element the next
// iteration reads. Hits, misses and an else-if chain.
function build(data: Uint8Array, children: Int32Array, n: number): void {
  for (let i = 0; i < n; i++) { children[2 * i] = -1; children[2 * i + 1] = -1; }
  for (let i = 1; i < n; i++) {
    let cand = 0;
    for (;;) {
      const slot = data[i] < data[cand] ? 2 * cand : 2 * cand + 1;
      if (children[slot] < 0) { children[slot] = i; break; }
      cand = children[slot];
    }
  }
}
function descend(data: Uint8Array, children: Int32Array, probe: number, depth: number): number {
  let cand = 0;
  let path = 1;
  while (cand >= 0 && depth-- > 0) {
    if (data[cand] < data[probe]) {
      path = path * 2 + 1;
      cand = children[2 * cand + 1];
    } else {
      path = path * 2;
      cand = children[2 * cand];
    }
  }
  return path;
}
// The same descent with a shared match length in the keys and a three-way chain.
function descend3(data: Uint8Array, children: Int32Array, probe: number, len: number, depth: number): string {
  let cand = 0;
  let lt = 0, eq = 0, gt = 0;
  let trail = "";
  while (cand >= 0 && depth-- > 0) {
    if (data[cand + len] < data[probe + len]) {
      lt++;
      cand = children[2 * cand + 1];
    } else if (data[cand + len] === data[probe + len]) {
      eq++;
      cand = children[2 * cand] >= 0 ? children[2 * cand] : children[2 * cand + 1];
    } else {
      gt++;
      cand = children[2 * cand];
    }
    trail += cand + ",";
  }
  return lt + "/" + eq + "/" + gt + " " + trail;
}
// Signed elements, and a descent that ends because a read misses.
function descendSigned(data: Int8Array, next: Int32Array, start: number): string {
  let cand = start;
  let s = "";
  for (let steps = 0; steps < 12; steps++) {
    if (data[cand] <= data[cand + 1]) { s += "a"; cand = next[cand]; } else { s += "b"; cand = next[cand + 1]; }
  }
  return s + cand;
}
const N = 200;
const data = new Uint8Array(N);
let seed = 12345;
for (let i = 0; i < N; i++) { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; data[i] = seed >>> 24; }
const children = new Int32Array(2 * N);
build(data, children, N);
let sum = 0;
const paths: number[] = [];
for (let p = 0; p < N; p++) { const r = descend(data, children, p, 40); sum = (sum * 31 + r) >>> 0; if (p % 25 === 0) paths.push(r); }
console.log("descend", sum, paths.join(","));
console.log("past the end", descend(data, children, N, 40), descend(data, children, N + 5, 3), descend(data, children, -1, 40), descend(data, children, 1.5, 40));
for (const [probe, len] of [[10, 0], [10, 1], [199, 1], [50, 150], [0, 199], [3, -1], [3, 0.5], [7, NaN]]) console.log("descend3", probe, len, descend3(data, children, probe, len, 12));
const sd = new Int8Array([-3, 5, -128, 127, 0, 0, -1, 1, 9, -9]);
const nx = new Int32Array([2, 4, 6, 8, 1, 3, 5, 7, 9, 0, 11, -1]);
console.log("signed", [0, 1, 2, 3, 4, 5, 6, 7, 8, 9].map((s) => descendSigned(sd, nx, s)).join(" "));
// A plain array and a Float64Array through `any`: the declared tier misses, the arms are still chosen as node does.
const anyData: any = Array.from(data); anyData[3] = "77"; anyData[9] = undefined;
console.log("liar", descend(anyData, children, 5, 40), descend3(new Float64Array(Array.from(data)) as any, children, 10, 1, 12));
