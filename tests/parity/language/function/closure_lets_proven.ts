// Closure bodies with Number lets: plain, captured (cell), boxed, nested, recursive.
const out: string[] = [];
const mk = function (n: number) {
  let acc = 0;
  let scale = 1.5;
  for (let i = 0; i < n; i++) {
    acc += i * scale;
    scale = scale * 0.5 + 1;
  }
  return acc;
};
out.push(String(mk(10)));

// captured counter: stays a cell, written by the inner closure
const counter = function () {
  let c = 0;
  let step = 2;
  const inc = () => { c += step; return c; };
  inc(); inc();
  step = 3;
  inc();
  return c;
};
out.push(String(counter()));

// captured but never written after capture (copied value)
const snap = function (k: number) {
  let base = k * 2;
  const get = () => base + 1;
  let local = 0;
  for (let j = 0; j < 4; j++) local += get();
  return local;
};
out.push(String(snap(5)));

// nested closures: each has its own Number lets
const outer = function (m: number) {
  let a = m + 0.25;
  const inner = function (q: number) {
    let b = q * 3;
    let t = 0;
    for (let z = 0; z < 3; z++) t += b - z;
    return t;
  };
  let s = 0;
  for (let r = 0; r < 3; r++) s += inner(a + r);
  return s;
};
out.push(String(outer(2)));

// recursive closure with Number lets
const fib = function (n: number): number {
  let x = n;
  if (x < 2) return x;
  let y = fib(x - 1);
  let w = fib(x - 2);
  return y + w;
};
out.push(String(fib(20)));

// generator and async closures with Number lets
const gen = function* (n: number) {
  let v = 0.5;
  for (let i = 0; i < n; i++) { v = v * 2; yield v; }
};
let gs = 0;
for (const g of gen(5)) gs += g;
out.push(String(gs));

const asy = async function (n: number) {
  let total = 0;
  for (let i = 0; i < n; i++) { total += await Promise.resolve(i * 1.5); }
  return total;
};

// arrow closures inside an IIFE (CJS shape)
const lib = (function () {
  function hot(arr: Uint8Array, s: number) {
    let sum = 0;
    let k = s;
    for (let i = 0; i < arr.length; i++) { sum += arr[i] * k; k = k + 0.5; }
    return sum;
  }
  return { hot };
})();
const u = new Uint8Array(16); for (let i = 0; i < 16; i++) u[i] = i * 7;
out.push(String(lib.hot(u, 1)));

// a let that becomes NaN / -0 / Infinity
const edge = function () {
  let z = -0;
  let inf = 1 / z;
  let nan = 0 / 0;
  return [Object.is(z, -0), inf, nan, typeof nan].join(",");
};
out.push(edge());

asy(4).then((t) => { out.push(String(t)); console.log(out.join("\n")); });
