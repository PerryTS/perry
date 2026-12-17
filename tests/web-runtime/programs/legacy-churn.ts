// #16588: allocation churn keeps working on the web runtime: short-lived
// objects are reclaimed and the heap does not run out. Output is deterministic;
// the test bounds the time.
let sum = 0;
for (let i = 0; i < 2_000_000; i++) { const o = { i, a: [i] }; sum += o.a[0]; }
console.log("sum", sum);
let keep: any = null;
for (let r = 0; r < 20; r++) {
  const arr: any[] = [];
  for (let i = 0; i < 200_000; i++) arr.push({ i, s: "x" + i });
  keep = arr[r];
}
console.log("kept", keep.i, keep.s);
