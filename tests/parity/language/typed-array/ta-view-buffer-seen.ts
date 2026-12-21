// R-TA-VIEW: every way of observing a view's (or its owner's) buffer must
// open the view: the buffer is then transferred (detaching the owner), and
// the view must read as length 0 (node), not stale owner bytes.
function fill(o: Uint8Array): void { for (let i = 0; i < o.length; i++) o[i] = (i * 7 + 3) & 255; }

// c0: control: no observation
function sum_c0(v: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < v.length; i++) s = (s * 31 + v[i]) >>> 0;
  return s;
}
function run_c0(): void {
  const o = new Uint8Array(64);
  fill(o);
  const v = o.subarray(8, 40);
  console.log('c0 before', sum_c0(v), sum_c0(v.subarray(1, 9)));
  console.log('c0 again', sum_c0(v), v.length);
}
run_c0();

// c1a: named v.buffer on a view
function sum_c1a(v: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < v.length; i++) s = (s * 31 + v[i]) >>> 0;
  return s;
}
function run_c1a(): void {
  const o = new Uint8Array(64);
  fill(o);
  const v = o.subarray(8, 40);
  console.log('c1a before', sum_c1a(v), sum_c1a(v.subarray(1, 9)));
  const b = v.buffer;
  const t = (b as any).transfer();
  console.log('c1a after', sum_c1a(v), v.length, o.length, new Uint8Array(t)[9]);
}
run_c1a();

// c1b: named o.byteOffset + o.buffer on the owner
function sum_c1b(v: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < v.length; i++) s = (s * 31 + v[i]) >>> 0;
  return s;
}
function run_c1b(): void {
  const o = new Uint8Array(64);
  fill(o);
  const v = o.subarray(8, 40);
  console.log('c1b before', sum_c1b(v), sum_c1b(v.subarray(1, 9)));
  const off = o.byteOffset; const b = o.buffer; if (off !== 0) throw 1;
  const t = (b as any).transfer();
  console.log('c1b after', sum_c1b(v), v.length, o.length, new Uint8Array(t)[9]);
}
run_c1b();

// c1c: destructured {buffer} = v
function sum_c1c(v: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < v.length; i++) s = (s * 31 + v[i]) >>> 0;
  return s;
}
function run_c1c(): void {
  const o = new Uint8Array(64);
  fill(o);
  const v = o.subarray(8, 40);
  console.log('c1c before', sum_c1c(v), sum_c1c(v.subarray(1, 9)));
  const { buffer } = v; const b = buffer;
  const t = (b as any).transfer();
  console.log('c1c after', sum_c1c(v), v.length, o.length, new Uint8Array(t)[9]);
}
run_c1c();

// c1d: named v.byteOffset only, then buffer via owner of a sibling read
function sum_c1d(v: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < v.length; i++) s = (s * 31 + v[i]) >>> 0;
  return s;
}
function run_c1d(): void {
  const o = new Uint8Array(64);
  fill(o);
  const v = o.subarray(8, 40);
  console.log('c1d before', sum_c1d(v), sum_c1d(v.subarray(1, 9)));
  const off = v.byteOffset; const b = (v as any)['buf' + 'fer'];
  const t = (b as any).transfer();
  console.log('c1d after', sum_c1d(v), v.length, o.length, new Uint8Array(t)[9]);
}
run_c1d();

// c2a: %TypedArray%.prototype.buffer getter .call
function sum_c2a(v: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < v.length; i++) s = (s * 31 + v[i]) >>> 0;
  return s;
}
function run_c2a(): void {
  const o = new Uint8Array(64);
  fill(o);
  const v = o.subarray(8, 40);
  console.log('c2a before', sum_c2a(v), sum_c2a(v.subarray(1, 9)));
  const g = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array.prototype), 'buffer')!.get!; const b = g.call(v);
  const t = (b as any).transfer();
  console.log('c2a after', sum_c2a(v), v.length, o.length, new Uint8Array(t)[9]);
}
run_c2a();

// c2b: Reflect.get(v, 'buffer')
function sum_c2b(v: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < v.length; i++) s = (s * 31 + v[i]) >>> 0;
  return s;
}
function run_c2b(): void {
  const o = new Uint8Array(64);
  fill(o);
  const v = o.subarray(8, 40);
  console.log('c2b before', sum_c2b(v), sum_c2b(v.subarray(1, 9)));
  const b = Reflect.get(v, 'buffer');
  const t = (b as any).transfer();
  console.log('c2b after', sum_c2b(v), v.length, o.length, new Uint8Array(t)[9]);
}
run_c2b();
