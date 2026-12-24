// What a Buffer method runs of an argument that is an object (node
// lib/buffer.js, lib/internal/buffer.js, lib/internal/errors.js): the
// coercion of a converted one, the `constructor` name of a rejected one, and
// the inspection hooks inside a BigInt writer's value that is out of range.
// Each hook replaces a Number of `live` by a String.
const custom = Symbol.for("nodejs.util.inspect.custom");
const b: any = Buffer.from([1, 2, 3, 4, 5, 6, 7, 8]);

function show(name: string, run: () => unknown, live: { v: any }) {
  let result: string;
  try {
    result = String(run());
  } catch (e: any) {
    result = e.name + " " + e.code;
  }
  console.log(name, result, typeof live.v, live.v + 1);
}

function bigRange() {
  const live = { v: 1 as any };
  const o: any = { valueOf: () => 2n ** 70n, a: { [custom]() { live.v = "s"; return "c"; } } };
  show("writeBigInt64LE", () => b.writeBigInt64LE(o, 0), live);
}
function bigValue() {
  const live = { v: 1 as any };
  const o: any = { valueOf() { live.v = "s"; return 5n; } };
  show("writeBigUInt64BE", () => b.writeBigUInt64BE(o, 0), live);
}
function numValue() {
  const live = { v: 1 as any };
  const o: any = { valueOf() { live.v = "s"; return 5; } };
  show("writeInt8", () => b.writeInt8(o, 0), live);
}
function offsetName() {
  const live = { v: 1 as any };
  const o: any = { constructor: { get name() { live.v = "s"; return "N"; } } };
  show("readInt8", () => b.readInt8(o), live);
}
function offsetValue() {
  const live = { v: 1 as any };
  const o: any = { valueOf() { live.v = "s"; return 5; } };
  show("readInt8 valueOf", () => b.readInt8(o), live);
}
function encoding() {
  const live = { v: 1 as any };
  const o: any = { toString() { live.v = "s"; return "latin1"; } };
  show("write", () => b.write("ab", 0, 2, o), live);
}
function target() {
  const live = { v: 1 as any };
  const o: any = { get constructor() { live.v = "s"; return undefined; } };
  show("compare", () => b.compare(o), live);
}
function start() {
  const live = { v: 1 as any };
  const o: any = { valueOf() { live.v = "s"; return 2; } };
  show("hexSlice", () => b.hexSlice(o, 4), live);
}
function searchFrom() {
  const live = { v: 1 as any };
  const o: any = { valueOf() { live.v = "s"; return 2; } };
  show("indexOf", () => b.indexOf(7, o), live);
}
function copyStart() {
  const live = { v: 1 as any };
  const o: any = { valueOf() { live.v = "s"; return 2; } };
  show("copy", () => b.copy(Buffer.alloc(8), o), live);
}
for (const f of [
  bigRange, bigValue, numValue, offsetName, offsetValue, encoding, target, start, searchFrom, copyStart,
]) f();
