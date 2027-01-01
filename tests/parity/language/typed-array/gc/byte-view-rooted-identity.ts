// parity-gc: stress
// A byte-view proof must compare the current rooted receiver after a call,
// including the identity carried around an allocating loop.
let sum = 0;
const live: { view: Int32Array }[] = [];
for (let i = 0; i < 80; i++) {
  const view = new Int32Array([i, i + 1, i + 2]);
  live.push({ view });
  for (let j = 0; j < 3; j++) {
    sum += view[j];
    const churn = [{value: i}, {value: j}];
    sum += churn[1].value;
  }
}
for (let i = 0; i < live.length; i++) {
  if (live[i].view[2] !== i + 2) throw new Error("stale view");
}
console.log(sum);
