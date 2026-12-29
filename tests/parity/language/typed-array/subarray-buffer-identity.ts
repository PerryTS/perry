// `subarray` and the ArrayBuffer behind it: one object for every view of the
// memory, whichever view reads `buffer` first, and none after a transfer.
const show = (n: string, f: () => any) => { try { console.log(n, f()); } catch (e: any) { console.log(n, "throws", e.name); } };
function viewFirst(): string {
  const d = new Uint8Array(8);
  const v = d.subarray(2, 6);
  const b = v.buffer;
  return [b === d.buffer, v.buffer === b, v.byteOffset, v.byteLength, b.byteLength].join();
}
function ownerFirst(): string {
  const d = new Float32Array(8);
  const v = d.subarray(2, 6);
  const b = d.buffer;
  return [b === v.buffer, v.byteOffset, v.byteLength, b.byteLength].join();
}
function ownerBefore(): string {
  const d = new Uint16Array(8);
  const b = d.buffer;
  const v = d.subarray(2);
  return [b === v.buffer, v.subarray(1).buffer === b, v.subarray(1).byteOffset].join();
}
function nested(): string {
  const d = new Uint8Array(8);
  const v = d.subarray(1).subarray(2, -1);
  v[0] = 7;
  return [d.join(), v.length, v.byteOffset, v.buffer === d.buffer].join(" ");
}
function transferred(): string {
  const d = new Uint8Array([1, 2, 3, 4]);
  const v = d.subarray(1);
  const moved = (v.buffer as any).transfer();
  return [d.length, v.length, v.byteOffset, moved.byteLength, d.buffer === v.buffer, d.buffer === moved, (d.buffer as any).detached].join();
}
show("view first", viewFirst);
show("owner first", ownerFirst);
show("owner before", ownerBefore);
show("nested", nested);
show("transferred", transferred);
show("detached receiver", () => { const d = new Uint8Array(4); (d.buffer as any).transfer(); return d.subarray(0).length; });
show("detached by begin", () => {
  const d = new Uint8Array(4);
  return d.subarray({ valueOf() { (d.buffer as any).transfer(); return 1; } } as any).length;
});
show("tracking", () => {
  const b = new (ArrayBuffer as any)(4, { maxByteLength: 8 });
  const d = new Uint8Array(b);
  const open = d.subarray(1), fixed = d.subarray(1, 3);
  b.resize(8);
  return [open.length, fixed.length, open.buffer === b].join();
});
show("shrunk by begin", () => {
  const b = new (ArrayBuffer as any)(8, { maxByteLength: 8 });
  const d = new Uint8Array(b, 0, 8);
  return d.subarray({ valueOf() { b.resize(4); return 1; } } as any, 8).length;
});
show("shared", () => {
  const b = new SharedArrayBuffer(8);
  const v = new Int32Array(b).subarray(1);
  return [v.buffer === b, v.byteOffset, v.length].join();
});
show("growable shared", () => {
  const b = new (SharedArrayBuffer as any)(4, { maxByteLength: 8 });
  const v = new Uint8Array(b).subarray(1);
  b.grow(8);
  return [v.buffer === b, v.length].join();
});
show("species", () => {
  class Mine extends Uint8Array {}
  const v = new Mine(4).subarray(1);
  return [v instanceof Mine, v.length].join();
});
show("own constructor", () => {
  const d: any = new Uint8Array(4);
  d.constructor = { [Symbol.species]: Int8Array };
  const v = d.subarray(2);
  return [v.constructor.name, v.length, v.buffer === d.buffer].join();
});
for (const seed of [1, 3, 4]) {
  const data = new Uint8Array(16);
  data[4] = seed;
  const part = data.subarray(2);
  let sum = 0;
  for (let i = 0; i < data.length; i++) sum += data[i];
  console.log(part.length, part[2], sum);
}
