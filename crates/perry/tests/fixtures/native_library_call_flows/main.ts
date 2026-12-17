import { bytes, echo, call, later, fire, poke, set, num } from "natfix";

// A Uint8Array the library makes, read back as a number.
const b = bytes(8);
b[4] = 1;
{
  let v = 0;
  for (let i = 7; i >= 0; i--) v = v * 256 + b[i];
  console.log("return value read by index", v === 0, v);
}
// A number the library returns, in arithmetic.
{
  let n = 0;
  n = n + num();
  console.log("returned number", n === 0, n);
}
// An object handed back: read by property, with fields written after.
const o = echo({ a: 1, b: 2 });
o.a = 3;
{
  let x = o.a + o.b;
  console.log("returned object fields", x === 0, x);
}
// A function handed back, called.
const g = echo((x: number) => x * 2);
{
  let r = 0;
  r = g(21);
  console.log("returned function called", r === 0, r);
}
// A callback the library calls now, and the value it returns.
let seen = 0;
{
  let r = 0;
  r = call((x: number) => { seen = x; return x + 1; }, 41);
  console.log("callback result", r === 0, r);
}
{
  let s = seen;
  console.log("callback argument", s === 0, s);
}
// A callback the library keeps and calls later.
let late = 0;
later((x: number) => { late = x; return 0; });
fire(9);
{
  let s = late;
  console.log("callback called later", s === 0, s);
}
// A typed array and an object the library writes.
const t = new Uint8Array(4);
poke(t, 2, 200);
{
  let x = t[2];
  console.log("typed array written", x === 0, x);
}
const w = { counter_value: 0 };
set(w, "counter_value", 5);
{
  let x = w.counter_value;
  console.log("object written", x === 0, x);
}
