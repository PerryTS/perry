// WebAssembly.Memory.prototype.grow detaches the old `memory.buffer`: every
// view of it has length 0, reads `undefined` and drops stores. Views of a
// given buffer carry no birth length, so no fixed length may be assumed for
// them. Views of 8 bytes, 8 KiB and the whole first page, read and stored
// after the grow, directly and from an async function.
function sum(v: any, n: number) {
  let u = 0, s = 0;
  for (let i = 0; i < n; i++) { if (v[i] === undefined) u++; else s += v[i]; }
  return `undef ${u} sum ${s}`;
}
function fill(v: any, n: number, x: number) {
  for (let i = 0; i < n; i++) v[i] = x;
}
function grown() {
  const mem = new WebAssembly.Memory({ initial: 1, maximum: 4 });
  const small = new Uint8Array(mem.buffer, 0, 8);
  const kib = new Float64Array(mem.buffer, 8, 1024);
  const page = new Uint8Array(mem.buffer);
  fill(small, 8, 1);
  fill(kib, 1024, 2);
  console.log("before", small.length, kib.length, page.length, sum(small, 8), sum(kib, 1024));
  const old = mem.buffer;
  console.log("grow", mem.grow(1), old.byteLength, mem.buffer.byteLength);
  console.log("after", small.length, kib.length, page.length, sum(small, 8), sum(kib, 1024), sum(page, 16));
  fill(small, 8, 5);
  fill(kib, 1024, 6);
  console.log("stores dropped", small[0], kib[1023], small.length + kib.length);
  const fresh = new Uint8Array(mem.buffer);
  const fk = new Float64Array(mem.buffer, 8, 1024);
  console.log("fresh", fresh.length, sum(fresh, 8), sum(fk, 1024));
  fill(fresh, 8, 7);
  console.log("fresh store", fresh[7] + 1);
  return "";
}
grown();
const run = async (f: () => string) => f();
await run(grown);
