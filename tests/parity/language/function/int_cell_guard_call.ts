// R-CELL-GUARD: the guard `c > 0` narrows the captured counter only up to
// the first call: `other()` may write the cell (here it resets it to 0), so
// the decrement after it must see the new value and may go negative.
function make() {
  let c = 0;
  let resets = 0;
  const other = (k: number) => {
    if (k % 3 === 0) {
      c = 0;
      resets++;
    }
  };
  const step = (k: number) => {
    if (c > 0) {
      other(k);
      c--;
      return c;
    }
    c = 5;
    return 99;
  };
  return { step, get: () => [c, resets] };
}
const m = make();
let acc = 0;
const seen: number[] = [];
for (let k = 0; k < 40; k++) {
  const r = m.step(k);
  acc = (acc * 3 + r) | 0;
  if (k < 12) seen.push(r);
}
console.log(acc, seen.join(","), m.get().join(":"));
