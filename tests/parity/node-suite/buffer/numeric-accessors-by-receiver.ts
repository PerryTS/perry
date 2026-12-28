// The fixed-width accessors of every kind of receiver, offset and value.
import { Buffer } from "node:buffer";

const names = [
  "UInt8", "Int8", "UInt16BE", "UInt16LE", "Int16BE", "Int16LE", "UInt32BE", "UInt32LE",
  "Int32BE", "Int32LE", "FloatBE", "FloatLE", "DoubleBE", "DoubleLE", "Uint8", "Uint16BE",
  "Uint16LE", "Uint32BE", "Uint32LE",
];
const attempt = (f: () => any): string => {
  try {
    const r = f();
    return Object.is(r, -0) ? "-0" : String(r);
  } catch (e: any) {
    return `${e.name} ${e.code} ${e.message}`;
  }
};
const read = (b: any, i: any) => [
  attempt(() => b.readUInt8(i)), attempt(() => b.readInt16LE(i)), attempt(() => b.readUInt32BE(i)),
  attempt(() => b.readFloatLE(i)), attempt(() => b.readDoubleBE(i)),
].join(" | ");
const write = (b: any, v: any, i: any) => [
  attempt(() => b.writeInt8(v, i)), attempt(() => b.writeUInt16BE(v, i)),
  attempt(() => b.writeInt32LE(v, i)), attempt(() => b.writeFloatBE(v, i)),
  attempt(() => b.writeDoubleLE(v, i)),
].join(" | ");

const buf = Buffer.alloc(16);
for (const name of names) {
  for (const v of [0, 1, -1, 1.5, 127, 128, 255, 256, 65535, -32769, 4294967295, 4294967296, NaN,
    Infinity, -0, 1e300]) {
    const w = attempt(() => (buf as any)["write" + name](v, 5));
    console.log(name, v, w, attempt(() => (buf as any)["read" + name](5)), buf.toString("hex"));
  }
}
const offsets: any[] = [undefined, 0, -0, 1, 7, 8, 12, 13, 15, 16, 17, -1, 0.5, NaN, Infinity,
  "1", null, true, {}, 4294967296, 1n];
for (const i of offsets) {
  console.log(String(i), read(buf, i));
  console.log(String(i), write(buf, 1, i));
}
for (const v of ["12", null, undefined, true, { valueOf: () => 7 }, [], "x", 3n, Symbol("s")] as any[]) {
  console.log(String(v), write(buf, v, 2), buf.toString("hex"));
}
console.log(attempt(() => buf.readUInt8()), attempt(() => (buf as any).writeUInt8()));
console.log(attempt(() => (buf as any).readUInt8(1, 2, 3)));

const memory = new ArrayBuffer(12);
const over = Buffer.from(memory, 2, 8);
over.writeUInt32BE(0xdeadbeef, 0);
console.log(read(over, 0), new Uint8Array(memory).join());
const cut = over.subarray(3);
cut.writeInt16BE(-2, 1);
console.log(read(cut, 1), read(cut, 4));
structuredClone(memory, { transfer: [memory] });
console.log(read(over, 0));
const flexible = new ArrayBuffer(8, { maxByteLength: 16 } as any);
const tracking = Buffer.from(flexible);
tracking.writeUInt16LE(513, 6);
(flexible as any).resize(16);
console.log(tracking.length, read(tracking, 6), read(tracking, 8));
(flexible as any).resize(4);
console.log(tracking.length, read(tracking, 2));
const shared = Buffer.from(new SharedArrayBuffer(8));
shared.writeInt32BE(-5, 4);
console.log(read(shared, 0), shared.readInt32BE(4));
for (const other of [undefined, null, 5, "s", {}, { readUInt8: (i: any) => "own " + i }]) {
  console.log(read(other, 0));
}

class Packet {
  #at = 0;
  at = 0;
  b: Buffer;
  constructor(b: Buffer) {
    this.b = b;
  }
  next() {
    return this.b.readUInt16BE(this.at++);
  }
  put(v: number) {
    this.at = this.b.writeInt16LE(v, this.at);
    return this;
  }
  both() {
    return this.b.readInt8(this.#at++) + this.b.readInt8(this.#at++);
  }
}
const packet = new Packet(Buffer.from([1, 2, 3, 4, 5]));
console.log(packet.next(), packet.next(), packet.at, packet.both());
console.log(packet.put(-3).put.name, packet.at, packet.b.toString("hex"), attempt(() => packet.put(1)));

// An argument that changes the member runs the one read before it.
const victim: any = Buffer.from([9, 8, 7, 6]);
const shadow = () => {
  victim.readUInt8 = () => "shadow";
  return 1;
};
console.log(victim.readUInt8(shadow()), victim.readUInt8(1));
delete victim.readUInt8;
console.log(victim.readUInt8(1), victim?.readUInt8(2), victim.readUInt8?.(3), victim.nothing?.(shadow()));
let missing: any;
console.log(attempt(() => missing.readUInt8(shadow())), missing?.readUInt8(0));
const args: [number] = [2];
console.log(victim.readUInt8(...args), Buffer.prototype.readUInt8.call(victim, 0));

class Tagged extends Buffer {
  readUInt16LE(i: any): any {
    return "tagged " + super.readUInt16LE(i);
  }
}
const tagged: any = Object.setPrototypeOf(Buffer.from([1, 2]), Tagged.prototype);
console.log(tagged.readUInt16LE(0), tagged.readInt8(1));

function totals(b: Buffer, n: number) {
  let sum = 0;
  const list: string[] = [];
  for (let i = 0; i < n; i++) {
    b.writeUInt32LE((i * 2654435761) >>> 0, i % 13);
    sum += b.readInt16BE(i % 15) + b.readUInt32BE(i % 13);
    if (i % 50 === 0) list.push(String(sum) + "x".repeat(20));
  }
  return sum + list.length;
}
console.log(totals(Buffer.alloc(16), 600));

const saved = Buffer.prototype.readInt8;
(Buffer.prototype as any).readInt8 = function (i: number) {
  return "patched " + saved.call(this, i);
};
console.log((victim as any).readInt8(1), packet.b.readInt8(0), packet.b.readUInt8(0));
Buffer.prototype.readInt8 = saved;
console.log(victim.readInt8(1));
