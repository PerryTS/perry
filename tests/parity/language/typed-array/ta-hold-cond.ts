// R-TA-HOLD-COND: a loop whose calls stand in a branch keeps its typed
// arrays held, and every call in it refreshes them: the callee rebinds,
// detaches, resizes, writes, throws or collects.
function fresh(n: number, mul: number): Uint8Array {
  const a = new Uint8Array(n);
  for (let i = 0; i < n; i++) a[i] = (i * mul) & 255;
  return a;
}
let G = fresh(64, 1);
let H = new Int32Array(64);
for (let i = 0; i < 64; i++) H[i] = i * 3;
let junk: object[] = [];

function rebind(): void {
  G = fresh(64, 7);
}
function sumRebind(n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    s += G[i] + G[i + 1] + G[i + 2] + G[i + 3] + G[i + 4] + G[i + 5] + G[i + 6] + G[i + 7] + G[i + 8] + G[i + 9] + G[i + 10] + G[i + 11];
    if (i === 20) rebind();
    s += G[i] * 3;
  }
  return s;
}
console.log("rebind", sumRebind(50));

function detach(): void {
  G.buffer.transfer(8);
}
function sumDetach(n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    s += (G[i] | 0) + (G[i + 1] | 0) + (G[i + 2] | 0) + (G[i + 3] | 0) + (G[i + 4] | 0) + (G[i + 5] | 0) + (G[i + 6] | 0) + (G[i + 7] | 0) + (G[i + 8] | 0) + (G[i + 9] | 0) + (G[i + 10] | 0) + (G[i + 11] | 0);
    if (i === 13) detach();
    G[i] = 5;
    s += G.length;
  }
  return s;
}
console.log("detach", sumDetach(40), G.length);

G = fresh(64, 3);
function writer(i: number): void {
  G[i + 1] = 250;
  H[i + 1] = -7;
}
function sumWrite(n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    if ((i & 3) === 1) writer(i);
    s += G[i] + G[i + 1] + G[i + 2] + G[i + 3] + G[i + 4] + G[i + 5] + G[i + 6] + G[i + 7] + G[i + 8] + G[i + 9] + G[i + 10] + G[i + 11];
    s += H[i] + H[i + 1] + H[i + 2] + H[i + 3] + H[i + 4] + H[i + 5] + H[i + 6] + H[i + 7] + H[i + 8] + H[i + 9] + H[i + 10] + H[i + 11];
    H[i] = s & 1023;
  }
  return s;
}
console.log("write", sumWrite(50), H[10], H[11]);

const rb = new ArrayBuffer(64, { maxByteLength: 128 });
let R = new Uint8Array(rb);
for (let i = 0; i < 64; i++) R[i] = i + 1;
function resize(n: number): void {
  rb.resize(n);
}
function sumResize(n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    s += (R[i] | 0) + (R[i + 1] | 0) + (R[i + 2] | 0) + (R[i + 3] | 0) + (R[i + 4] | 0) + (R[i + 5] | 0) + (R[i + 6] | 0) + (R[i + 7] | 0) + (R[i + 8] | 0) + (R[i + 9] | 0) + (R[i + 10] | 0) + (R[i + 11] | 0);
    if (i === 10) resize(16);
    else if (i === 30) resize(128);
    R[i] = 9;
    s += R.length;
  }
  return s;
}
console.log("resize", sumResize(100), R.length, R[5], R[20], R[99]);

G = fresh(64, 5);
function boom(i: number): void {
  G = fresh(64, 11);
  throw new RangeError("at " + i);
}
function sumThrow(n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    G[i] = G[i] + G[i + 1] + G[i + 2] + G[i + 3] + G[i + 4] + G[i + 5] + G[i + 6] + G[i + 7] + G[i + 8] + G[i + 9] + G[i + 10] + G[i + 11];
    if (i === 9) boom(i);
    s += G[i];
  }
  return s;
}
try {
  console.log("throw", sumThrow(30));
} catch (e) {
  console.log("threw", (e as Error).message, G[0], G[9], G[10]);
}

function churn(i: number): void {
  const keep: object[] = [];
  for (let k = 0; k < 20000; k++) keep.push({ k, s: "x" + k });
  junk = keep.slice(0, 8);
  if (i === 33) G = fresh(64, 13);
}
function sumCollect(n: number): number {
  const local = fresh(64, 9);
  let s = 0;
  for (let i = 0; i < n; i++) {
    s += local[i] + local[i + 1] + local[i + 2] + local[i + 3] + local[i + 4] + local[i + 5] + local[i + 6] + local[i + 7] + local[i + 8] + local[i + 9] + local[i + 10] + local[i + 11];
    s += G[i] + G[i + 1] + G[i + 2] + G[i + 3] + G[i + 4] + G[i + 5] + G[i + 6] + G[i + 7] + G[i + 8] + G[i + 9] + G[i + 10] + G[i + 11];
    if (i % 11 === 0) churn(i);
    local[i] = s & 255;
  }
  return s + local[40];
}
console.log("collect", sumCollect(50), junk.length);

G = fresh(64, 2);
function sumNested(n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    s += G[i] + G[i + 1] + G[i + 2] + G[i + 3] + G[i + 4] + G[i + 5] + G[i + 6] + G[i + 7] + G[i + 8] + G[i + 9] + G[i + 10] + G[i + 11];
    for (let j = 0; j < 8; j++) s += G[i + j] ^ H[j];
    if (i === 17 || i === 31) rebind();
    for (let j = 0; j < 4; j++) H[j] = G[i + j];
  }
  return s;
}
console.log("nested", sumNested(48), H[0], H[3]);

G = fresh(64, 4);
let ticks = 0;
function tick(i: number): void {
  ticks++;
  if (i === 25) G = fresh(64, 17);
}
function sumEvery(n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    s += G[i] + G[i + 1] + G[i + 2] + G[i + 3] + G[i + 4] + G[i + 5] + G[i + 6] + G[i + 7] + G[i + 8] + G[i + 9] + G[i + 10] + G[i + 11];
    tick(i);
  }
  return s;
}
console.log("every", sumEvery(50), ticks);

// A for update that writes a local and then reads it, with the call in a branch.
G = fresh(64, 6);
function sumUpdate(n: number): number {
  let s = 0;
  let t = 0;
  for (let i = 0; n - i > 0; i++, t = G[i]) {
    s += t + G[i] + G[i + 1] + G[i + 2] + G[i + 3] + G[i + 4] + G[i + 5] + G[i + 6] + G[i + 7] + G[i + 8] + G[i + 9] + G[i + 10] + G[i + 11];
    if (t === 90) rebind();
  }
  return s + t;
}
console.log("update", sumUpdate(50));

function sumSwitch(n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    s += (G[i] + G[i + 1] + G[i + 2] + G[i + 3] + G[i + 4] + G[i + 5] + G[i + 6] + G[i + 7] + G[i + 8] + G[i + 9] + G[i + 10] + G[i + 11]) | 0;
    switch (i & 15) {
      case 3:
        rebind();
      case 4:
        s += G[i] | 0;
        break;
      case 9:
        detach();
        break;
    }
    s += G.length + (G[i] | 0);
  }
  return s;
}
console.log("switch", sumSwitch(40), G.length);

// The rebinding, the throw and the writing update again, in loops that are
// held. A callee as small as `rebind` is inlined, so the loop itself writes
// the binding and holds nothing; these callees have a loop and stay calls.
function rebindFar(mul: number): void {
  const a = new Uint8Array(64);
  for (let i = 0; i < 64; i++) a[i] = (i * mul) & 255;
  G = a;
}
function boomFar(i: number): void {
  const a = new Uint8Array(64);
  for (let k = 0; k < 64; k++) a[k] = (k * 11) & 255;
  G = a;
  throw new RangeError("at " + i);
}
G = fresh(64, 8);
function heldRebind(n: number, when: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    s += (G[i] | 0) + (G[i + 1] | 0) + (G[i + 2] | 0) + (G[i + 3] | 0) + (G[i + 4] | 0) + (G[i + 5] | 0) + (G[i + 6] | 0) + (G[i + 7] | 0) + (G[i + 8] | 0) + (G[i + 9] | 0) + (G[i + 10] | 0) + (G[i + 11] | 0);
    if (i === when) rebindFar(7);
    s += (G[i] | 0) * 3;
    G[i] = s & 255;
  }
  return s;
}
console.log("held rebind", heldRebind(50, 20), G[20], G[49]);
G = fresh(64, 8);
console.log("held rebind", heldRebind(70, 0), G[0], G[63]);

let caught = 0;
function catches(i: number): void {
  try {
    boomFar(i);
  } catch (e) {
    caught += (e as Error).message.length;
  }
}
// The callee rebinds and throws; its handler returns into the loop, or (at
// `out`) the throw leaves the loop.
function heldThrow(n: number, out: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    s += (G[i] | 0) + (G[i + 1] | 0) + (G[i + 2] | 0) + (G[i + 3] | 0) + (G[i + 4] | 0) + (G[i + 5] | 0) + (G[i + 6] | 0) + (G[i + 7] | 0) + (G[i + 8] | 0) + (G[i + 9] | 0) + (G[i + 10] | 0) + (G[i + 11] | 0);
    if (i % 13 === 9) {
      if (i === out) boomFar(i);
      else catches(i);
    }
    G[i] = (G[i] | 0) + (s & 7);
    s += G[i] | 0;
  }
  return s;
}
G = fresh(64, 9);
console.log("held throw", heldThrow(50, -1), caught, G[9], G[48]);
for (const at of [22, 35]) {
  G = fresh(64, 10);
  try {
    console.log("held throw", heldThrow(50, at));
  } catch (e) {
    console.log("held threw", (e as Error).message, caught, G[8], G[at], G[at + 1]);
  }
}
// A handler inside the loop's own body: such a function holds nothing.
function catchInLoop(n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    try {
      s += (G[i] | 0) + (G[i + 1] | 0) + (G[i + 2] | 0) + (G[i + 3] | 0);
      if (i % 10 === 4) boomFar(i);
      s += 1000;
    } catch (e) {
      s += (G[i] | 0) * 5;
    }
  }
  return s;
}
console.log("catch in loop", catchInLoop(40), catchInLoop(12));

// The update writes `i` and then reads by it, and the storing form.
function heldUpdate(n: number, when: number): number {
  let s = 0;
  let t = 0;
  for (let i = 0; n - i > 0; i++, t = G[i] | 0) {
    s += t + (G[i] | 0) + (G[i + 1] | 0) + (G[i + 2] | 0) + (G[i + 3] | 0) + (G[i + 4] | 0) + (G[i + 5] | 0) + (G[i + 6] | 0) + (G[i + 7] | 0) + (G[i + 8] | 0) + (G[i + 9] | 0) + (G[i + 10] | 0) + (G[i + 11] | 0);
    if (i === when) rebindFar(7);
  }
  return s + t;
}
function heldUpdateStore(n: number, when: number): number {
  let s = 0;
  for (let i = 0; n - i > 0; i++, G[i] = (s + i) & 255) {
    s += (G[i] | 0) + (G[i + 1] | 0) + (G[i + 2] | 0) + (G[i + 3] | 0) + (G[i + 4] | 0) + (G[i + 5] | 0) + (G[i + 6] | 0) + (G[i + 7] | 0) + (G[i + 8] | 0) + (G[i + 9] | 0) + (G[i + 10] | 0) + (G[i + 11] | 0);
    if (i === when) rebindFar(7);
  }
  return s + (G[n] | 0);
}
G = fresh(64, 12);
console.log("held update", heldUpdate(50, 15), heldUpdate(80, 63));
G = fresh(64, 14);
console.log("held update store", heldUpdateStore(50, 15), G[15], G[16], heldUpdateStore(70, 40), G[63]);
