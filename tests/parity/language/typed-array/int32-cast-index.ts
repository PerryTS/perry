// A typed array indexed by `i | 0`, or by a helper that returns it, in a
// counted loop: every start, bound and change of the array that makes the
// int32 another element than the counter, or the element absent.
function idx(i: number): number {
  return i | 0;
}

function bytes(n: number): Uint8Array {
  const a = new Uint8Array(n);
  for (let i = 0; i < n; i++) a[i] = i * 7 + 3;
  return a;
}

function copyCast(dst: Uint8Array, src: Uint8Array, from: number, to: number): string {
  for (let i = from; i < to; i++) {
    const j = i | 0;
    dst[j] = (src[j] + 1) & 255;
  }
  return dst.join();
}

function copyHelper(dst: Uint8Array, src: Uint8Array, from: number, to: number): string {
  for (let i = from; i < to; i++) {
    dst[idx(i)] = (src[idx(i)] + 1) & 255;
  }
  return dst.join();
}

function copyDown(dst: Uint8Array, src: Uint8Array, from: number): string {
  for (let i = from; i >= 0; i--) {
    const j = i | 0;
    dst[j] = (src[j] + 1) & 255;
  }
  return dst.join();
}

for (const copy of [copyCast, copyHelper]) {
  console.log("all", copy(new Uint8Array(12), bytes(12), 0, 12));
  console.log("empty", copy(new Uint8Array(3), bytes(3), 2, 2));
  console.log("past the end", copy(new Uint8Array(5), bytes(9), 0, 9));
  console.log("short source", copy(new Uint8Array(9), bytes(5), 0, 9));
  console.log("negative start", copy(new Uint8Array(6), bytes(6), -3, 6));
  console.log("fraction", copy(new Uint8Array(6), bytes(6), 0.5, 6));
  console.log("negative zero", copy(new Uint8Array(6), bytes(6), -0, 6));
  console.log("fraction below zero", copy(new Uint8Array(6), bytes(6), -0.5, 6));
  // `i | 0` of 2 ** 31 is -2 ** 31, and of 2 ** 32 is 0 again.
  console.log("past 2^31", copy(new Uint8Array(4), bytes(4), 2147483646, 2147483651));
  console.log("past 2^32", copy(new Uint8Array(4), bytes(4), 4294967294, 4294967299));
  const own = bytes(6);
  console.log("one array", copy(own, own, 0, 6));
  const shared = bytes(8);
  console.log("overlap", copy(shared.subarray(1), shared, 0, 7), shared.join());
}
console.log("down", copyDown(new Uint8Array(6), bytes(6), 5));
console.log("down from past the end", copyDown(new Uint8Array(6), bytes(6), 8));

function changedAfterCast(a: Uint8Array, n: number): number {
  let sum = 0;
  for (let i = 0; i < n; i++) {
    let j = i | 0;
    j = j + 2;
    sum = sum + (a[j] === undefined ? 1000 : a[j]);
  }
  return sum;
}
console.log("index changed", changedAfterCast(bytes(8), 8));

function changedInArm(a: Uint8Array, n: number): string {
  const out = new Uint8Array(n);
  for (let i = 0; i < n; i++) {
    let j = i | 0;
    if (i > 3) j = j - 4;
    out[i] = a[j];
  }
  return out.join();
}
console.log("index changed in an arm", changedInArm(bytes(8), 8));

function counterChanged(a: Uint8Array, n: number): number {
  let sum = 0;
  for (let i = 0; i < n; i++) {
    const j = i | 0;
    i = i + 1;
    sum = sum + a[j];
  }
  return sum;
}
console.log("counter changed", counterChanged(bytes(9), 9));

function offsetCast(a: Uint8Array, from: number, to: number): string {
  const seen: unknown[] = [];
  for (let i = from; i < to; i++) {
    const j = (i + 1) | 0;
    seen.push(a[j]);
  }
  return seen.join();
}
console.log("offset", offsetCast(bytes(5), 0, 5), offsetCast(bytes(5), 2147483646, 2147483649));

function replaced(n: number): string {
  let a = bytes(n);
  const first = a;
  for (let i = 0; i < n; i++) {
    const j = i | 0;
    if (i === 3) a = new Uint8Array(n);
    a[j] = a[j] + 1;
  }
  return first.join() + " / " + a.join();
}
console.log("replaced", replaced(8));

function detached(n: number, at: number): string {
  const a = bytes(n);
  const seen: unknown[] = [];
  for (let i = 0; i < n; i++) {
    const j = i | 0;
    if (i === at) structuredClone(a.buffer, { transfer: [a.buffer as ArrayBuffer] });
    a[j] = 1;
    seen.push(a[j]);
  }
  return seen.join() + " " + a.length;
}
console.log("detached", detached(6, 3));

function shortened(n: number, at: number, to: number): string {
  const buffer = new ArrayBuffer(n, { maxByteLength: n });
  const a = new Uint8Array(buffer);
  const seen: unknown[] = [];
  for (let i = 0; i < n; i++) {
    const j = idx(i);
    if (i === at) buffer.resize(to);
    a[j] = i + 1;
    seen.push(a[j]);
  }
  return seen.join() + " " + a.length;
}
console.log("shortened", shortened(8, 4, 5));

// A store whose value conversion detaches or shortens the array it stores to.
function storeValue(a: Uint8Array, n: number, value: () => number): string {
  for (let i = 0; i < n; i++) {
    const j = i | 0;
    a[j] = { valueOf: value } as unknown as number;
  }
  return a.join() + " " + a.length;
}
const resizable = new ArrayBuffer(6, { maxByteLength: 6 });
let calls = 0;
console.log(
  "shortened by the value",
  storeValue(new Uint8Array(resizable), 6, () => {
    calls++;
    if (calls === 3) resizable.resize(2);
    return calls;
  }),
  calls,
);

// A loop entered with an array that is already detached, or already short.
const gone = bytes(4);
structuredClone(gone.buffer, { transfer: [gone.buffer as ArrayBuffer] });
let sum = 0;
for (let i = 0; i < 4; i++) {
  const j = i | 0;
  gone[j] = 1;
  sum = sum + (gone[j] === undefined ? 1 : 100);
}
console.log("detached before", sum, gone.length);
const tracked = new ArrayBuffer(8, { maxByteLength: 8 });
const view = new Uint8Array(tracked);
tracked.resize(3);
console.log("short before", copyCast(view, bytes(8), 0, 8));
