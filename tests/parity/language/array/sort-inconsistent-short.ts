// Comparators with no consistent order over arrays of 2..63 elements. The
// result, and the exact sequence of comparator calls with their arguments,
// must be Node's: below V8's minimum run length the sort takes V8's steps
// (binary insertion after the first natural run for Arrays, from the second
// element on for sort of up to seven elements; a top-down merge sort for typed
// arrays). Each line prints a hash of the result and of the
// call sequence, and whether the result is still a permutation of the input.
let calls = 0;
const comparators: [string, (a: any, b: any) => any][] = [
  ["a-b", (a, b) => a - b],
  ["b-a", (a, b) => b - a],
  ["never equal", (a, b) => (a < b ? -1 : 1)],
  ["boolean", (a, b) => a > b],
  ["always 1", () => 1],
  ["always -1", () => -1],
  ["mixed", (a, b) => ((a * 7 + b * 3) % 5) - 2],
  ["by call", () => ((Math.imul(++calls, 2654435761) >>> 7) % 3) - 1],
  ["odd returns", (a, b) => {
    const k = ++calls % 5;
    return k === 0 ? NaN : k === 1 ? undefined : k === 2 ? "1" : k === 3 ? null : a - b;
  }],
];

function data(n: number, nan: boolean): number[] {
  const out: number[] = [];
  let s = (n * 2654435761) >>> 0;
  for (let i = 0; i < n; i++) {
    s = (Math.imul(s, 1103515245) + 12345) >>> 0;
    const v = (s >>> 16) % 23;
    out.push(nan && v % 5 === 0 ? NaN : v);
  }
  return out;
}
function word(x: number): number {
  return x !== x ? 99 : x | 0;
}
function hash(xs: ArrayLike<number>): number {
  let h = 17;
  for (let i = 0; i < xs.length; i++) h = (Math.imul(h, 31) + word(xs[i])) | 0;
  return h;
}
function multiset(xs: ArrayLike<number>): string {
  return Array.from(xs, word).sort((a, b) => a - b).join();
}

function arrayLike(d: number[], cmp: (a: any, b: any) => any): number[] {
  const o: any = { length: d.length };
  d.forEach((x, i) => (o[i] = x));
  Array.prototype.sort.call(o, cmp);
  return Array.from(o as ArrayLike<number>);
}

for (const kind of ["Array", "Array toSorted", "array-like", "Float64Array", "Int32Array"]) {
  for (const [name, f] of comparators) {
    const lines: string[] = [];
    for (let n = 2; n < 64; n++) {
      calls = 0;
      let trace = 17;
      const cmp = (a: any, b: any) => {
        trace = (Math.imul(trace, 31) + word(a) * 7 + word(b)) | 0;
        return f(a, b);
      };
      const d = data(n, kind !== "Int32Array");
      const want = multiset(kind === "Int32Array" ? new Int32Array(d) : d);
      const r =
        kind === "Array" ? d.sort(cmp)
        : kind === "Array toSorted" ? d.toSorted(cmp)
        : kind === "array-like" ? arrayLike(d, cmp)
        : kind === "Float64Array" ? new Float64Array(d).sort(cmp)
        : new Int32Array(d).sort(cmp);
      lines.push(`${n}:${hash(r)}/${trace}${multiset(r) === want ? "" : " LOST"}`);
    }
    console.log(kind, name, lines.join(" "));
  }
}
