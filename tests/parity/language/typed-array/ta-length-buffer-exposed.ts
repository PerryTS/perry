// Rule C1-B1: a view whose buffer was read (`.buffer`, `.byteOffset`: HARD kind B1) still finds `length` on the
// %TypedArray%.prototype getter. Holders of the buffer resize, grow, detach or rewrite it; each changes only the
// Number the getter returns (0 once detached or out of bounds), and every read below must see the new value.
// Negative controls: the same views without a buffer read, and an own `length` defined on a view.

function sum(v: Uint8Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s += v[i] ?? 100;
  return s;
}

// (a) a resizable buffer and a length-tracking view: shrink and grow through the exposed buffer.
function resizeTracking(): string {
  const v = new Uint8Array(new ArrayBuffer(8, { maxByteLength: 16 }));
  for (let i = 0; i < v.length; i++) v[i] = i + 1;
  const b: any = v.buffer;
  const out: number[] = [v.length, sum(v, v.length)];
  b.resize(3);
  out.push(v.length, sum(v, v.length), v.byteLength);
  b.resize(12);
  out.push(v.length, sum(v, v.length));
  let s = 0;
  for (let i = 0; i < v.length; i++) {
    if (i === 4) b.resize(6);
    s += v[i] ?? 100;
  }
  out.push(s, v.length);
  return out.join(",");
}

// (b) transfer() and transferToFixedLength() detach the exposed buffer: length 0.
function detach(fixed: boolean): string {
  const v = new Uint8Array(6);
  v.fill(2);
  const n0 = v.length;
  const b: any = v.buffer;
  const nb = fixed ? b.transferToFixedLength() : b.transfer();
  const n1 = v.length;
  return [n0, n1, sum(v, n1), sum(v, n0), String(v[0]), nb.byteLength, b.detached].join(",");
}

// (b2) structuredClone with a transfer list detaches it too.
function detachClone(): string {
  const v = new Float64Array(4);
  const b = v.buffer;
  const c = structuredClone(b, { transfer: [b] });
  return [v.length, c.byteLength, v.byteOffset].join(",");
}

// (c) a fixed-length view on a resizable buffer that shrinks past it: out of bounds, length 0, then back.
function fixedOnResizable(): string {
  const rab = new ArrayBuffer(8, { maxByteLength: 16 });
  const v = new Uint8Array(rab, 2, 4);
  v.fill(5);
  const b: any = v.buffer;
  const out: number[] = [v.length, v.byteOffset];
  b.resize(5);
  out.push(v.length, sum(v, v.length), v.byteOffset);
  b.resize(16);
  out.push(v.length, sum(v, v.length));
  return out.join(",");
}

// (d) a growable SharedArrayBuffer and a length-tracking view.
function sabGrow(): string {
  const v = new Uint8Array(new SharedArrayBuffer(4, { maxByteLength: 16 }));
  v.fill(1);
  const b: any = v.buffer;
  const n0 = v.length;
  b.grow(12);
  return [n0, v.length, sum(v, v.length)].join(",");
}

// (e) the oxipng shape: a DataView over the view's buffer writes bytes the view reads back.
function dataViewBytes(data: Uint8Array): string {
  const n = data.length;
  const dv = new DataView(data.buffer, data.byteOffset, n);
  for (let i = 0; i + 4 <= n; i += 4) dv.setUint32(i, 0x01020304, true);
  let s = 0;
  for (let i = 0; i < n; i++) s += data[i];
  return [n, s, data.length].join(",");
}

// (f) subarray views: a length-tracking subarray, a fixed one, and their buffer.
function subarrays(): string {
  const v = new Uint8Array(new ArrayBuffer(10, { maxByteLength: 20 }));
  for (let i = 0; i < v.length; i++) v[i] = i;
  const tail = v.subarray(4);
  const mid = v.subarray(2, 6);
  const b: any = tail.buffer;
  const out: number[] = [tail.length, mid.length, sum(tail, tail.length), mid.byteOffset];
  b.resize(5);
  out.push(tail.length, mid.length, sum(tail, tail.length), sum(mid, mid.length));
  b.resize(20);
  out.push(tail.length, mid.length);
  return out.join(",");
}

// Controls: no buffer read; an own `length` defined on a view.
function plain(): string {
  const v = new Int16Array(5);
  v.fill(3);
  return [v.length, sum(v as any, v.length)].join(",");
}
function ownLength(): string {
  const v: any = new Uint8Array(4);
  const b = v.buffer;
  Object.defineProperty(v, "length", { value: 2 });
  return [v.length, b.byteLength].join(",");
}

console.log("a", resizeTracking());
console.log("b", detach(false), detach(true));
console.log("b2", detachClone());
console.log("c", fixedOnResizable());
console.log("d", sabGrow());
console.log("e", dataViewBytes(new Uint8Array(12)), dataViewBytes(new Uint8Array(new ArrayBuffer(20), 4, 9)));
console.log("f", subarrays());
console.log("ctl", plain(), ownLength());
