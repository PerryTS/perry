// The declaration names one element kind, the constructor another: every
// access has the kind of the array that was constructed.
function float64AsBytes() {
  const f: Uint8Array = new Float64Array(4) as any;
  f[0] = 300.5;
  f[1] = -1;
  return [f[0], f[1], f[0] | 0, f.length].join();
}
function aliased() {
  const g = new Float64Array(8);
  for (let i = 0; i < 8; i++) g[i] = 300.5 + i;
  const f: Uint8Array = g as any;
  let s = "";
  for (let i = 0; i < 8; i++) s += f[i] + ",";
  return s;
}
function int8AsBytes() {
  const f: Uint8Array = new Int8Array(4) as any;
  f[0] = 200;
  f[1] = 5;
  return [f[0], f[1]].join();
}
function clampedAsBytes() {
  const f: Uint8Array = new Uint8ClampedArray(4) as any;
  f[0] = 300;
  f[1] = -7;
  f[2] = 1.5;
  return [f[0], f[1], f[2]].join();
}
function float64AsBuffer() {
  const f: Buffer = new Float64Array(4) as any;
  f[0] = 300.5;
  return f[0];
}
function bytesAsFloat64() {
  const f: Float64Array = new Uint8Array(4) as any;
  f[0] = 300.5;
  return f[0];
}
function loop() {
  const f: Uint8Array = new Float64Array(128) as any;
  for (let i = 0; i < 128; i++) f[i] = i % 2 ? 1e16 : 1.5;
  let s = 0;
  for (let i = 0; i < 128; i += 4) {
    s += f[i];
    s += f[i + 1];
    s += f[i + 2];
    s += f[i + 3];
  }
  return s;
}
const top: Uint8Array = new Float64Array(4) as any;
top[1] = 7.5;
let sum = 0;
for (let i = 0; i < 4; i++) sum += top[i];

console.log(float64AsBytes());
console.log(aliased());
console.log(int8AsBytes());
console.log(clampedAsBytes());
console.log(float64AsBuffer());
console.log(bytesAsFloat64());
console.log(loop());
console.log(top[1], sum);
