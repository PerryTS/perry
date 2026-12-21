// A throw held by an async function's `finally` across an `await` is rethrown
// after the `finally` completes, however much the `finally` allocates before
// and after the `await`. The completion lives in the async frame record; on
// wasm32 its address is re-read from the frame's root after every collection
// point, also inside a catch body (reached through catchswitch / catchret).

let sink = 0;
function churn(m: number): number {
  let keep: any[] = [];
  for (let i = 0; i < m; i++) {
    keep.push({ i, s: "s" + i, a: [i, i + 1] });
    if (keep.length > 500) {
      sink += keep.length;
      keep = [];
    }
  }
  return 1;
}
const mk = (n: number): any => ({ again: n + 1, s: "re" + n, deep: { list: [n, "x" + n] } });
const tick = () => new Promise<void>((r) => setTimeout(r, 0));
let size = 0;
async function catchRethrows(n: number): Promise<any> {
  try { await Promise.reject(1); } catch { throw mk(n); } finally { churn(size); await tick(); churn(size); }
}
async function tryThrows(n: number): Promise<any> {
  try { await null; throw mk(n); } finally { churn(size); await tick(); churn(size); }
}
async function* gen(): any {
  try { yield 1; } finally { churn(size); await tick(); churn(size); }
}
async function genThrow(n: number): Promise<any> {
  const g = gen();
  await g.next();
  await g.throw(mk(n));
}
async function main(): Promise<void> {
  const fns: [string, (n: number) => Promise<any>][] = [
    ["catch rethrows", catchRethrows],
    ["try throws", tryThrows],
    ["async gen.throw", genThrow],
  ];
  const wrong = [0, 0, 0];
  for (let k = 0; k < 100; k++) {
    size = (k * 7919) % 30000;
    for (let f = 0; f < fns.length; f++) {
      let got: any = "resolved";
      try { await fns[f][1](k); } catch (e: any) { got = e; }
      if (JSON.stringify(got) !== JSON.stringify(mk(k))) wrong[f]++;
    }
  }
  for (let f = 0; f < fns.length; f++) console.log(fns[f][0], "wrong", wrong[f]);
}
main();
