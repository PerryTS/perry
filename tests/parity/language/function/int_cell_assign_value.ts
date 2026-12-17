// R-INT-CELL: an assignment expression yields the assigned value, not the
// cell's ToInt32 of it.
function make(arr: Uint8Array) {
  let d = 0;
  const set = (k: number) => (d = arr[k]);
  const shift = () => d >> 0;
  const high = () => d >>> 7;
  return { set, shift, high };
}
const m = make(new Uint8Array([200, 3]));
console.log(m.set(0), m.shift(), m.high());
console.log(m.set(99), m.shift(), m.high());
let c = 0;
const bump = () => (c = (c + 5) & 15);
console.log(bump(), bump(), bump(), c);
