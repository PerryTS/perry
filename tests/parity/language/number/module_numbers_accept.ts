// R-NUM-GLOBAL: module bindings that only ever hold Numbers.
let a = 0;
var b = 1.5;
const c = 7;
let loop = 0;
let t = 0;
let n = 10;
let called = 0;
let step = 5;
let comp = 1;
let x = 1;
let y = 2;
let ox = 3;
let clo = 0;
let gen = 0;
let nan = 0;
let nz = 1;
let inf = 0;
let big = 9007199254740990;
let tried = 4;

function probeA() { return a + 1; }
function probeB() { return b + 1; }
function probeC() { return c + 1; }
function bumpCalled() { called = called + 1; }
function runLoop() { for (let i = 0; i < 100; i++) { loop = loop + i; a += 2; b = b * 1.01; } }
function forUpdate() {
  let i = 0;
  let sum = 0;
  t = -1;
  for (; n - i > 0; i++, t = i * 3, sum += t + 1) { sum += t; }
  return sum;
}
function steps() { step++; ++step; step--; --step; step++; return step + 1; }
function compound() { comp += 4; comp -= 1; comp *= 3; comp /= 2; comp %= 5; comp **= 3; comp <<= 1; comp >>>= 0; return comp + 1; }
function swap() { [x, y] = [y, x]; ({ p: ox } = { p: ox + x }); return x + y + ox; }
function mk() { return () => { clo = clo + 1; return clo + 0.5; }; }
function* g() { for (let i = 0; i < 4; i++) { gen = gen + 2; yield gen + 1; gen++; } }
function thrower(k: number): number { if (k > 2) throw new Error("boom " + k); return k * 10; }
function tries() {
  for (let k = 0; k < 5; k++) {
    try { tried = thrower(k); } catch (e: any) { console.log("caught", e.message, tried + 1); }
  }
  return tried + 1;
}

runLoop();
console.log(probeA(), probeB(), probeC(), loop + 1);
console.log(forUpdate(), t + 1);
for (let i = 0; i < 50; i++) bumpCalled();
console.log(called + 1);
console.log(steps(), step);
console.log(compound(), comp);
console.log(swap(), x, y, ox);
const f = mk(); f(); f();
console.log(f(), clo + 1);
for (const v of g()) console.log(v, gen + 1);
nan = 0 / 0;
console.log(nan + 1, nan === nan, typeof nan);
nz = -0;
console.log(Object.is(nz + -0, -0), 1 / nz, Object.is(nz, -0), String(nz), nz + 0);
inf = 1 / 0;
console.log(inf + 1, -inf - 1, inf - inf);
big++; big++;
console.log(big + 0, big === 9007199254740992);
big++;
console.log(big + 1, big);
console.log(tries(), tried);
async function later() { await null; a = a + 100; await null; return a + 1; }
later().then(v => console.log("later", v, a));
a = a + 1;
console.log("sync", a);
