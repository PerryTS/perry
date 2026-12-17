// `-0` is no int32: a parameter that receives it and shows its sign
// (`x * 0.5` is `-0`) is not entered as an int.

// The zero-sign solve passes the demand through a product with no interval
// (it may be `-0`). An int use asks for an int here.
function halfOrOne(x: number): number { return (x | 0) === 7 ? 1 : x * 0.5; }
for (let i = 0; i < 3; i++) console.log("int use", i, Object.is(halfOrOne(i * -1), -0));

// No int use: direct calls pass small integers, a call through
// a value passes `-0` to the boxed entry.
function half(x: number): number {
  let s = 0;
  for (let i = 0; i < 3; i++) s = (s + i) | 0;
  if (s === 99) console.log("x");
  return x * 0.5;
}
console.log(half(4), half(6), half(8));
const o = { half, k: 1 };
for (let i = 0; i < 3; i++) console.log("method", i, Object.is(o.half(i * -1), -0));

function pick(data: Uint8Array, at: number, x: number): number {
  let sum = 0;
  for (let i = at; i < data.length; i++) sum = (sum * 31 + data[i]) | 0;
  if (sum === 12345) console.log("x");
  return x * 0.5;
}
function other(data: Uint8Array, at: number, x: number): number { return data[at] + x; }
const data = new Uint8Array(40);
for (let i = 0; i < 40; i++) data[i] = i * 7;
console.log(pick(data, 1, 4), pick(data, 2, 6), pick(data, 3, 8));
const fns = [pick, other];
for (let i = 0; i < 3; i++) console.log("element", i, Object.is(fns[i >> 1](data, 3, i * -1), -0));
