// An element site inside a function the compiler inlines at its only call
// has two copies: the inlined one, which runs, and the original body, which
// no call reaches any more. The facts for the site come from the copy that
// runs: the typed-array store and read take the proven path, and the stored
// values, a valueOf that allocates on a young owner and a never-called
// function keep Node's results.
const N = Number(process.argv[2] ?? "32") | 0;

function put(d: Uint8Array, i: number, v: any): void {
  d[i] = v;
}
function putAny(d: any, i: number, v: any): void {
  d[i] = v;
}
function get(d: Uint8Array, i: number): number {
  return d[i];
}
function never(e: Uint8Array): void {
  e[2] = 3;
}
function churn(): number {
  const keep: object[] = [];
  for (let k = 0; k < 16384; k++) keep.push({ k, s: "x" + k });
  return keep.length === 16384 ? 7 : 0;
}

const young = new Uint8Array(N);
put(young, 6, { valueOf() { return churn(); } });
putAny(young, 7, 300);
put(young, 8, -1);
put(young, 9, 2.9);
put(young, N, 5);
put(young, 1.5, 5);
console.log(young[6], young[7], young[8], young[9], young.length, get(young, 6), get(young, N));
console.log((young as any)[1.5], (young as any)[N]);
if (N < 0) never(young);
console.log(young[2], typeof never);
