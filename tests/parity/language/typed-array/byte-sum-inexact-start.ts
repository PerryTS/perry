// A sum of bytes may be reordered only while every partial sum is an exact
// integer. The first loop adds what an array of another kind holds, declared
// as bytes: it leaves the sum at 2^53, where each `+ 1` rounds back, or at a
// fraction.
function twoLoops(f: Uint8Array, bytes: Uint8Array) {
  let s = 0;
  for (let i = 0; i < 100; i++) s += f[i];
  for (let i = 0; i < 4096; i++) s += bytes[i];
  return s;
}
function oneLoop(f: Uint8Array, bytes: Uint8Array) {
  let s = 0;
  for (let i = 0; i < 64; i++) {
    s += f[i];
    s += bytes[i];
    s += bytes[i + 1];
  }
  return s;
}
function nested(f: Uint8Array, bytes: Uint8Array) {
  let s = 0;
  for (let i = 0; i < 64; i++) {
    s += f[i];
    for (let j = 0; j < 64; j++) s += bytes[j];
  }
  return s;
}
function buffers(f: Buffer, bytes: Buffer) {
  let s = 0;
  for (let i = 0; i < 64; i++) s += f[i];
  for (let i = 0; i < 4096; i++) s += bytes[i];
  return s;
}
function assigned(f: Uint8Array, bytes: Uint8Array) {
  let s = 0;
  let i;
  for (i = 0; i < 100; i++) s += f[i];
  for (i = 0; i < 4096; i++) s += bytes[i];
  return s;
}
function local() {
  const f: Uint8Array = new Float64Array(100) as any;
  (f as any)[0] = 2 ** 53;
  const bytes = new Uint8Array(4096).fill(1);
  let s = 0;
  for (let i = 0; i < 100; i++) s += f[i];
  for (let i = 0; i < 4096; i++) s += bytes[i];
  for (let i = 0; i < 4096; i += 2) {
    s += bytes[i];
    s += bytes[i + 1];
  }
  return s;
}

const o: any = JSON.parse("{}");
o.big = new Float64Array(100);
o.big[0] = 2 ** 53;
o.negative = new Float64Array(100);
o.negative[3] = -(2 ** 53) - 2;
o.fractions = new Float64Array(100).map((_, i) => 0.1 * (i + 1));
o.floats = new Float32Array(100).map((_, i) => -0.1 * i);
o.nan = new Float64Array(100).fill(NaN, 7, 8);
o.infinite = new Float64Array(100).fill(Infinity, 7, 8);
o.array = Array.from({ length: 100 }, (_, i) => i * 0.3);
o.short = new Uint8Array(3);
o.bytes = new Uint8Array(4096).fill(1);
for (const key of Object.keys(o)) {
  const f = o[key];
  console.log(
    key,
    twoLoops(f, o.bytes),
    oneLoop(f, o.bytes),
    nested(f, o.bytes),
    buffers(f, o.bytes),
    assigned(f, o.bytes),
  );
}
console.log("local", local());
