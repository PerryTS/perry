// The place of a typed array's elements is computed once per binding. The
// array must then stay alive across every call that may collect, also when
// nothing but that binding names it and no path after the loop reads it.
const gc = (globalThis as any).gc as undefined | (() => void);
let junk: unknown[] = [];

// Garbage of the arrays' own sizes, so freed memory is written over.
function churn(k: number): number {
  junk = [];
  for (let i = 0; i < 40; i++) {
    junk.push(new Uint32Array(64).fill(0xdeadbeef), new Uint32Array(5000).fill(0xdeadbeef));
    junk.push({ k, i, s: "x" + i });
  }
  if (gc) gc();
  return junk.length;
}

// Small: the elements stand behind the header. Large: in a native block.
function small(n: number): number {
  const a = new Uint32Array(64);
  for (let i = 0; i < 64; i++) a[i] = i * 3 + 1;
  let s = 0;
  for (let i = 0; i < n; i++) {
    s = (s + a[i & 63]) >>> 0;
    if ((i & 7) === 0) churn(i);
    a[(i * 5) & 63] += 1;
  }
  return s;
}
function large(n: number): number {
  const a = new Uint32Array(5000);
  for (let i = 0; i < 5000; i++) a[i] = i ^ 0x55;
  let s = 0;
  for (let i = 0; i < n; i++) {
    s = (s + a[(i * 37) % 5000]) >>> 0;
    if ((i & 7) === 0) churn(i);
    a[(i * 11) % 5000] = s;
  }
  return s;
}

// No exit but a throw from the callee.
function thrower(i: number, n: number): void {
  churn(i);
  if (i === n) throw new Error("out at " + i);
}
function endless(n: number, out: number[]): void {
  const a = new Uint32Array(64);
  for (let i = 0; i < 64; i++) a[i] = 1000 + i;
  for (let i = 0; ; i++) {
    out[i] = a[i & 63];
    thrower(i, n);
  }
}

// An early return from inside the loop, and one before it.
function early(n: number): number {
  const a = new Int32Array(64);
  for (let i = 0; i < 64; i++) a[i] = -i;
  if (n < 0) return n;
  for (let i = 0; i < 64; i++) {
    churn(i);
    if (a[i] === -n) return a[(i + 1) & 63];
  }
  return 1;
}

// The only call that can collect is the loop's own poll.
function polls(n: number): number {
  const a = new Float64Array(64);
  for (let i = 0; i < 64; i++) a[i] = i / 2;
  let s = 0;
  let last: number[] = [];
  for (let i = 0; i < n; i++) {
    last = [i, s, a[i & 63]];
    s = (s + last[2]) % 100003;
  }
  return s + last.length;
}

// A parameter the caller gives up: only the callee's binding names it.
function sum(a: Uint32Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    s = (s + a[i & 63]) >>> 0;
    if ((i & 15) === 0) churn(i);
  }
  return s;
}
function given(n: number): number {
  return sum(new Uint32Array(64).fill(7), n) + sum(new Uint32Array(64).fill(9), n);
}

// The same with a callee too large and too often called to be copied, and with
// a second array of another kind that dies first.
function pair(a: Uint32Array, b: Int16Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    if (i < 20) s += b[i & 31];
    s = (s + a[i & 63]) >>> 0;
    if (i % 9 === 0) churn(i);
    for (let j = 0; j < 3; j++) {
      a[(i + j) & 63] = (a[(i + j) & 63] + s) >>> 0;
      if (s % 7 === j) s = (s + churn(j)) >>> 0;
    }
  }
  return s;
}
function pairs(n: number): number {
  let s = 0;
  for (let k = 0; k < 3; k++) {
    s ^= pair(new Uint32Array(64).fill(k), new Int16Array(32).fill(-k), n);
    s ^= pair(new Uint32Array(64).fill(3), new Int16Array(32).fill(k), n + k);
  }
  return s;
}

// Declared again on every turn: each turn has its own array.
function perTurn(n: number): number {
  let s = 0;
  for (let t = 0; t < n; t++) {
    const a = new Uint16Array(32);
    for (let i = 0; i < 32; i++) a[i] = t + i;
    churn(t);
    for (let i = 0; i < 40; i++) s += i < 32 ? a[i] : a[i] === undefined ? 1 : 1e6;
  }
  return s;
}

// Keys that are none, on a resolved binding.
function keys(ks: number[]): string {
  const a = new Uint8Array(16);
  let r = "";
  for (let i = 0; i < ks.length; i++) {
    a[ks[i]] = i + 1;
    r += String(a[ks[i]]) + ",";
  }
  return r + a.join("");
}

// Two copies of each function, for one length each: a binding that can hold
// arrays of two lengths isn't resolved.
//
// The address of an element, or the element, taken before a call that
// collects, with the array named by the binding alone.
function wash(k: number, r: number): number {
  churn(k);
  return r;
}
const plus = (x: number, y: number): number => x + y;
function beforeSmall(a: Uint32Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    a[i] = wash(i, i + 2);
    a[i + 1] += wash(i, 3);
    s += plus(a[i + 2], wash(i, 1));
    a[wash(i, i + 4)] = a[i];
    s += a[i] + a[i + 1] + a[i + 4];
  }
  return s;
}
function beforeLarge(a: Uint32Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    a[i] = wash(i, i + 2);
    a[i + 1] += wash(i, 3);
    s += plus(a[i + 2], wash(i, 1));
    a[wash(i, i + 4)] = a[i];
    s += a[i] + a[i + 1] + a[i + 4];
  }
  return s;
}

// `fill` gives the receiver back; the binding stays the array it was.
function filledSmall(a: Uint32Array, n: number): number {
  const b = new Uint32Array(5000);
  let s = 0;
  for (let i = 0; i < n; i++) {
    a.fill(i + 1);
    b.fill(i, 3, 40);
    churn(i);
    s += a[i] + b[i] + (a.fill(2, 5) === a ? 1 : 0);
    s += a[i + 5];
  }
  return s;
}
function filledLarge(a: Uint32Array, n: number): number {
  const b = new Uint32Array(5000);
  let s = 0;
  for (let i = 0; i < n; i++) {
    a.fill(i + 1);
    b.fill(i, 3, 40);
    churn(i);
    s += a[i] + b[i] + (a.fill(2, 5) === a ? 1 : 0);
    s += a[i + 5];
  }
  return s;
}

// Arguments that collect and write elements of the receiver, and the other
// methods that work in place, with the array named by the binding alone.
function lateSmall(t: Uint32Array, n: number): string {
  const w = (at: number, v: number): number => {
    churn(at);
    t[at] = 900 + v;
    return v;
  };
  const obj = (at: number, v: number): any => ({ valueOf: () => w(at, v) });
  const seen: number[] = [];
  const add = (): void => {
    let s = 0;
    for (let i = 0; i < 64; i++) s = (s * 7 + t[i]) >>> 0;
    seen.push(s);
  };
  for (let i = 0; i < n; i++) {
    t[i] = i;
    t.fill(w(3, i + 1));
    add();
    t.fill(i + 2, w(4, 5), w(50, 40));
    add();
    t.fill(obj(5, i + 3));
    add();
    t.fill(obj(6, 7), obj(7, 8), obj(8, 30));
    add();
    seen.push(t.fill(0).length, t.fill(1).fill(2, 1)[1], t[0]);
    for (let j = 0; j < 64; j++) t[j] = (j * 37 + i) & 63;
    t.sort((x, y) => {
      if (((x + y) & 15) === 0) churn(x);
      return y - x;
    });
    add();
    seen.push(t.reverse().length, t[i]);
    churn(i);
    t.copyWithin(w(9, 1), w(10, 20), w(11, 33));
    add();
    t.set(new Uint32Array([1, 2, 3]), w(12, 6));
    t.set([w(13, 4), 5], 30);
    add();
  }
  return seen.join(",");
}
function lateLarge(t: Uint32Array, n: number): string {
  const w = (at: number, v: number): number => {
    churn(at);
    t[at] = 900 + v;
    return v;
  };
  const obj = (at: number, v: number): any => ({ valueOf: () => w(at, v) });
  const seen: number[] = [];
  const add = (): void => {
    let s = 0;
    for (let i = 0; i < 64; i++) s = (s * 7 + t[i]) >>> 0;
    seen.push(s);
  };
  for (let i = 0; i < n; i++) {
    t[i] = i;
    t.fill(w(3, i + 1));
    add();
    t.fill(i + 2, w(4, 5), w(50, 40));
    add();
    t.fill(obj(5, i + 3));
    add();
    t.fill(obj(6, 7), obj(7, 8), obj(8, 30));
    add();
    seen.push(t.fill(0).length, t.fill(1).fill(2, 1)[1], t[0]);
    for (let j = 0; j < 64; j++) t[j] = (j * 37 + i) & 63;
    t.sort((x, y) => {
      if (((x + y) & 15) === 0) churn(x);
      return y - x;
    });
    add();
    seen.push(t.reverse().length, t[i]);
    churn(i);
    t.copyWithin(w(9, 1), w(10, 20), w(11, 33));
    add();
    t.set(new Uint32Array([1, 2, 3]), w(12, 6));
    t.set([w(13, 4), 5], 30);
    add();
  }
  return seen.join(",");
}

// Read or written before the declaration has run.
function sw(k: number, w: boolean): number {
  switch (k) {
    case 0:
      const a = new Uint32Array(64);
      for (let i = 0; i < 64; i++) a[i] = i + 7;
      return a[3];
    case 1:
      if (w) a[0] = 5;
      return a[0];
  }
  return -1;
}
function turn(k: number): number {
  let s = 0;
  for (let t = 0; t < 3; t++) {
    if (t === k) s += a[0];
    const a = new Uint32Array(64);
    for (let i = 0; i < 64; i++) a[i] = i + t;
    s += a[2];
  }
  return s;
}
function ahead(k: number, w: boolean): number {
  let s = 0;
  if (k === 1) {
    if (w) a[0] = 5;
    s = a[0];
  }
  const a = new Int16Array(64);
  for (let i = 0; i < 64; i++) a[i] = i - 7;
  return s + a[4];
}
function jump(k: number): number {
  let s = 0;
  out: for (let t = 0; t < 4; t++) {
    past: {
      if (t === k) break past;
      if (t === 3 && k === 9) continue out;
      const a = new Float64Array(64);
      for (let i = 0; i < 64; i++) a[i] = i + t;
      if (k === 8) continue out;
      s += a[5];
    }
    s += 100;
  }
  return s;
}
function shown(f: () => number): string {
  try {
    return String(f());
  } catch (e) {
    return (e as Error).name;
  }
}

console.log(small(200), large(200));
const got: number[] = [];
try {
  endless(70, got);
} catch (e) {
  console.log((e as Error).message, got.length, got[0], got[63], got[70]);
}
console.log(early(5), early(-3), early(99));
console.log(polls(400000));
console.log(given(100));
console.log(pairs(60));
console.log(perTurn(20));
console.log(keys([0, 15, 16, -1, 1.5, NaN, -0, Infinity, 4294967296, 3]));
console.log(beforeSmall(new Uint32Array(64).fill(9), 12), beforeLarge(new Uint32Array(5000).fill(9), 12));
console.log(filledSmall(new Uint32Array(64), 20), filledLarge(new Uint32Array(5000), 20));
console.log(lateSmall(new Uint32Array(64), 3));
console.log(lateLarge(new Uint32Array(5000), 3));
for (const k of [0, 2, 1, 0]) {
  console.log(k, shown(() => sw(k, false)), shown(() => sw(k, true)), shown(() => turn(k)));
  console.log(shown(() => ahead(k, false)), shown(() => ahead(k, true)), shown(() => jump(k + 7)), jump(k));
}

// Left by process.exit alone.
function forever(n: number): never {
  const a = new Uint32Array(64);
  for (let i = 0; i < 64; i++) a[i] = 70 + i;
  let s = 0;
  for (let i = 0; ; i++) {
    s += a[i & 63];
    churn(i);
    if (i === n) {
      console.log("exit", s);
      process.exit(0);
    }
  }
}
forever(80);
