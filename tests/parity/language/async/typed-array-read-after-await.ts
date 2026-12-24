// A typed array declared in front of an await keeps its length and elements
// after it, in every form a body can suspend. The module body itself awaits.
const tick = () => new Promise<void>((r) => setTimeout(r, 1));
const sum = (a: ArrayLike<number>): number => {
  let s = 0;
  for (let i = 0; i < a.length; i++) s += a[i];
  return s;
};

const bytes = new Uint8Array(16);
for (let i = 0; i < bytes.length; i++) bytes[i] = i + 1;
const zeros = new Uint8Array(16);
const buf = Buffer.alloc(16);
for (let i = 0; i < 16; i++) buf[i] = i * 2;
let later = new Uint8Array(16);
for (let i = 0; i < later.length; i++) later[i] = i + 3;
const wide = new Float64Array(16);
for (let i = 0; i < wide.length; i++) wide[i] = i / 4;
const backing = new ArrayBuffer(16);
const shared = new Uint8Array(backing);
for (let i = 0; i < 16; i++) shared[i] = 200 - i;

await tick();
{
  let a = 0, z = 0, b = 0, l = 0, w = 0, h = 0;
  for (let i = 0; i < 16; i++) a += bytes[i] ?? 100;
  for (let i = 0; i < 16; i++) z += zeros[i] ?? 100;
  for (let i = 0; i < 16; i++) b += buf[i] ?? 100;
  for (let i = 0; i < 16; i++) l += later[i] ?? 100;
  for (let i = 0; i < 16; i++) w += wide[i] ?? 100;
  for (let i = 0; i < 16; i++) h += shared[i] ?? 100;
  console.log("module", a, z, b, l, w, h, bytes.length, buf.length, later[3]);
}

await new Response("abcdefgh").arrayBuffer();
let t = 0;
for (let i = 0; i < 16; i++) t += bytes[i] ?? 100;
for (let i = 0; i < 16; i++) zeros[i] = i;
console.log("module 2", t, sum(zeros), zeros.join());

for (let k = 0; k < 3; k++) {
  await tick();
  let s = 0;
  for (let i = 0; i < 16; i++) s += bytes[i] ?? 100;
  bytes[k] = 50;
  console.log("loop", k, s);
}

if (bytes.length === 16) {
  await tick();
}
let u = 0;
for (let i = 0; i < 16; i++) u += bytes[i] ?? 100;
console.log("branch", u);

for await (const q of [Promise.resolve(1), Promise.resolve(2)]) {
  let s = 0;
  for (let i = 0; i < 16; i++) s += bytes[i] ?? 100;
  console.log("for await", q, s);
}

try {
  await tick();
  await Promise.reject(new Error("stop"));
} catch (e: any) {
  let s = 0;
  for (let i = 0; i < 16; i++) s += bytes[i] ?? 100;
  console.log("catch", e.message, s);
} finally {
  await tick();
  let s = 0;
  for (let i = 0; i < 16; i++) s += buf[i] ?? 100;
  console.log("finally", s);
}

async function inAsync(n: number) {
  const v = new Uint8Array(n);
  for (let i = 0; i < n; i++) v[i] = i + 1;
  await tick();
  let s = 0;
  for (let i = 0; i < 16; i++) s += v[i] ?? 100;
  return s;
}
function* inGenerator() {
  const v = new Uint8Array(16);
  for (let i = 0; i < 16; i++) v[i] = i + 1;
  yield 1;
  let s = 0;
  for (let i = 0; i < 16; i++) s += v[i] ?? 100;
  yield s;
}
async function* inAsyncGenerator() {
  const v = new Uint8Array(16);
  for (let i = 0; i < 16; i++) v[i] = i + 1;
  yield 1;
  await tick();
  let s = 0;
  for (let i = 0; i < 16; i++) s += v[i] ?? 100;
  yield s;
}
console.log("async", await inAsync(16), await inAsync(4));
console.log("generator", [...inGenerator()].join());
for await (const q of inAsyncGenerator()) console.log("async generator", q);

import { table, total } from "./fixtures/typed-array-after-await-module.ts";
let m = 0;
for (let i = 0; i < 16; i++) m += table[i] ?? 100;
console.log("imported", total, m);
