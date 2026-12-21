// R-TA-INBOUNDS: element sites whose key lies inside a typed array's fixed
// length (rule TA-LEN) drop the bounds test. Reads and stores exactly at the
// bounds, one past them, and every way a buffer can be detached or resized
// (transfer, transferToFixedLength, through a subarray, a structuredClone
// transfer list, a postMessage transfer list, a resizable buffer, a detach in
// a callee): those must keep the test and read `undefined` like node.
const show = (t: ArrayLike<any>): string => Array.from({ length: t.length }, (_, i) => String(t[i])).join(",");

function atBounds(): string {
  const p = new Int32Array(64);
  for (let i = 0; i < 64; i++) p[i] = i * 3 - 7;
  let s = 0;
  for (let i = 0; i < 64; i++) s += p[i];
  for (let k = 0; k < 8; k++) for (let c = 0; c < 8; c++) p[8 * k + c] = p[8 * k + c] + k;
  const last = p[63], first = p[0];
  let past = 0;
  for (let i = 60; i <= 64; i++) past += p[i] === undefined ? 1 : 0;
  p[64] = 99;
  return "bounds " + s + " " + first + " " + last + " past=" + past + " p64=" + p[64] + " len=" + p.length;
}

function readAll(a: Uint8Array): string {
  let u = 0, s = 0;
  for (let i = 0; i < 8; i++) {
    const v = a[i];
    if (v === undefined) u++;
    else s += v;
  }
  for (let i = 0; i < 8; i++) a[i] = 7;
  return "s=" + s + " undef=" + u + " len=" + a.length;
}

function fill(a: Uint8Array): void {
  for (let i = 0; i < 8; i++) a[i] = i + 1;
}

function transferred(): string {
  const a = new Uint8Array(8);
  fill(a);
  const before = readAll(a);
  const moved = (a.buffer as any).transfer();
  return "transfer " + before + " | " + readAll(a) + " moved=" + moved.byteLength;
}

function transferredFixed(): string {
  const a = new Uint8Array(8);
  fill(a);
  (a.buffer as any).transferToFixedLength(4);
  return "transferToFixedLength " + readAll(a);
}

function viaSubarray(): string {
  const a = new Uint8Array(8);
  fill(a);
  const sub = a.subarray(2, 4);
  (sub.buffer as any).transfer();
  return "subarray " + readAll(a) + " sub=" + sub.length;
}

function viaClone(): string {
  const a = new Uint8Array(8);
  fill(a);
  const c = structuredClone(a, { transfer: [a.buffer] });
  return "structuredClone " + readAll(a) + " clone=" + show(c);
}

function viaPost(): string {
  const a = new Uint8Array(8);
  fill(a);
  const ch = new MessageChannel();
  ch.port1.postMessage(a.buffer, [a.buffer]);
  ch.port1.close();
  ch.port2.close();
  return "postMessage " + readAll(a);
}

function resizable(): string {
  const rab = new (ArrayBuffer as any)(8, { maxByteLength: 16 });
  const a = new Uint8Array(rab);
  fill(a);
  rab.resize(4);
  const r1 = readAll(a);
  rab.resize(12);
  return "resizable " + r1 + " | " + readAll(a);
}

function kill(t: Uint8Array): void {
  (t.buffer as any).transfer();
}

function inCallee(): string {
  const a = new Uint8Array(8);
  fill(a);
  const before = readAll(a);
  kill(a);
  return "callee " + before + " | " + readAll(a);
}

console.log(atBounds());
for (const f of [transferred, transferredFixed, viaSubarray, viaClone, viaPost, resizable, inCallee]) {
  try {
    console.log(f());
  } catch (e) {
    console.log(f.name + " threw " + (e as Error).name);
  }
}
