// toString with a range, the <encoding>Slice members, slice, subarray, the
// BigInt accessors and the variable-width ones, for every kind of receiver.
import { Buffer } from "node:buffer";

const attempt = (f: () => any): string => {
  try {
    const r = f();
    if (Buffer.isBuffer(r)) return `Buffer ${r.byteOffset % 8} ${r.toString("hex")}`;
    if (ArrayBuffer.isView(r)) return `${r.constructor.name} ${(r as any).join()}`;
    return `${typeof r} ${JSON.stringify(typeof r === "bigint" ? String(r) : r)}`;
  } catch (e: any) {
    return `${e.name} ${e.code} ${e.message}`;
  }
};
class Reader {
  buffer: any;
  encoding: any = "utf-8";
  offset = 0;
  constructor(buffer: any) {
    this.buffer = buffer;
  }
  text(n: any) {
    return attempt(() => this.buffer.toString(this.encoding, this.offset, this.offset + n));
  }
  bytes(n: any) {
    return attempt(() => this.buffer.slice(this.offset, this.offset + n));
  }
  view(n: any) {
    return attempt(() => this.buffer.subarray(this.offset, this.offset + n));
  }
}
const all = (b: any, i: any, j: any) => [
  attempt(() => b.toString("utf8", i, j)), attempt(() => b.toString("latin1", i, j)),
  attempt(() => b.toString("hex", i, j)), attempt(() => b.toString(undefined, i, j)),
  attempt(() => b.toString("utf8", i)), attempt(() => b.slice(i, j)), attempt(() => b.slice(i)),
  attempt(() => b.subarray(i, j)), attempt(() => b.subarray(i)), attempt(() => b.subarray()),
].join(" | ");

const source = Buffer.from("plain, é中😀 \0 end of the text", "utf8");
const positions: any[] = [undefined, 0, -0, 3, 8, 9, 12, source.length, source.length + 1, 1e12];
for (const i of positions) for (const j of positions) console.log(String(i), String(j), all(source, i, j));
for (const i of [-1, -4, 1.5, NaN, Infinity, -Infinity, "2", "x", null, true, { valueOf: () => 2 }, []] as any[]) {
  console.log(String(i), all(source, i, 9), all(source, 1, i));
}
for (const i of [1n, Symbol("s")] as any[]) console.log(String(i), attempt(() => source.subarray(i, 9)));
for (const e of ["utf8", "UTF-8", "Hex", "base64", "base64url", "binary", "ascii", "ucs2", "utf-16le",
  "nope", "", null, 5, {}] as any[]) {
  console.log(String(e), attempt(() => source.toString(e, 7, 13)), attempt(() => source.toString(e, 4, 4)));
}
for (const n of ["utf8", "latin1", "ascii", "hex", "base64", "base64url", "ucs2"]) {
  const member = n + "Slice";
  console.log(n, attempt(() => (source as any)[member](1, 9)), attempt(() => (source as any)[member]()));
}
const s: any = source;
console.log(attempt(() => s.utf8Slice(1, 9)), attempt(() => s.latin1Slice(7, 9)), attempt(() => s.asciiSlice(0, 5)),
  attempt(() => s.hexSlice(1, 3)), attempt(() => s.base64Slice(0, 4)), attempt(() => s.base64urlSlice(0, 4)),
  attempt(() => s.ucs2Slice(0, 4)), attempt(() => s.utf8Slice()), attempt(() => s.utf8Slice(20)));

const n: any = Buffer.alloc(12);
for (const v of [0n, 1n, -1n, 2n ** 63n - 1n, 2n ** 63n, -(2n ** 63n), -(2n ** 63n) - 1n, 2n ** 64n - 1n, 2n ** 64n, 5]) {
  console.log(String(v), attempt(() => n.writeBigInt64BE(v, 1)), attempt(() => n.readBigInt64BE(1)),
    attempt(() => n.writeBigUInt64LE(v, 2)), attempt(() => n.readBigUInt64LE(2)), attempt(() => n.readBigInt64LE(2)),
    attempt(() => n.readBigUint64BE()), n.toString("hex"));
}
for (const v of [0, 1, -1, 1.5, -1.5, 8388607, 8388608, 16777216, 140737488355327, 281474976710656, NaN, "7"]) {
  console.log(String(v), attempt(() => n.writeUIntBE(v, 0, 3)), attempt(() => n.writeIntLE(v, 3, 3)),
    attempt(() => n.writeIntBE(v, 6, 6)), attempt(() => n.readUIntBE(0, 3)), attempt(() => n.readIntLE(3, 3)),
    attempt(() => n.readIntBE(6, 6)), attempt(() => n.readUIntLE(6, 5)), n.toString("hex"));
}
for (const i of [undefined, -1, 0.5, 5, 9, 10, "1"] as any[]) {
  console.log(String(i), attempt(() => n.readBigInt64BE(i)), attempt(() => n.readUIntBE(i, 3)),
    attempt(() => n.writeIntLE(1, i, 6)), attempt(() => n.writeBigInt64LE(1n, i)));
}

// Every store a Buffer can stand on.
const memory = new ArrayBuffer(16);
const over = Buffer.from(memory, 2, 12);
over.write("0123456789ab");
console.log(all(over, 1, 5));
const touched: any = Buffer.from("touched by .buffer");
console.log(touched.buffer.byteLength > 0, all(touched, 1, 5), touched.readUIntBE(1, 3));
const part = touched.subarray(2, 9);
console.log(part.buffer === touched.buffer, all(part, 1, 5), part.readInt32LE(0));
const shared = Buffer.from(new SharedArrayBuffer(8));
shared.write("shared");
console.log(all(shared, 1, 5));
console.log(all(Buffer.alloc(0), 0, 0), attempt(() => (Buffer.alloc(0) as any).readBigInt64BE(0)));
console.log(all(new Uint8Array([1, 2, 3, 4, 5, 6]), 1, 4), all(new Int16Array([1, 2, 3, 4, 5]), 1, 4));
const flexible = new ArrayBuffer(8, { maxByteLength: 16 } as any);
const tracking = Buffer.from(flexible);
tracking.write("abcdefgh");
(flexible as any).resize(4);
console.log(tracking.length, all(tracking, 1, 6));
structuredClone(memory, { transfer: [memory] });
console.log(over.length, attempt(() => over.toString("utf8", 0, 4)), attempt(() => over.toString("utf8", 0, 0)));
for (const other of [undefined, null, 255, "a string", [1, 2, 3, 4], { toString: (...a: any[]) => "own " + a.join() }, 10n]) {
  console.log(attempt(() => (other as any).toString("utf8", 1, 2)), attempt(() => (other as any).subarray(1, 3)));
}

// Whose member runs.
const reader = new Reader(Buffer.from("a reader keeps its Buffer in a field"));
reader.offset = 2;
console.log(reader.text(6), reader.bytes(6), reader.view(6), reader.text("1"), reader.text(undefined));
reader.encoding = "nope";
console.log(reader.text(6), reader.text(0));
reader.encoding = "utf-8";
const own: any = Buffer.from("own members");
own.toString = (...a: any[]) => "own toString " + a.join();
own.slice = (...a: any[]) => "own slice " + a.join();
own.subarray = (...a: any[]) => "own subarray " + a.join();
reader.buffer = own;
console.log(reader.text(3), reader.bytes(3), reader.view(3), own.utf8Slice(0, 3));
class Text extends Uint8Array {
  toString(...a: any[]): string {
    return "class " + a.join();
  }
}
reader.buffer = new Text([65, 66, 67, 68]);
console.log(reader.text(2), reader.bytes(1), reader.view(1));
const child: any = Object.setPrototypeOf(Buffer.from("child"), {
  __proto__: Buffer.prototype,
  toString(...a: any[]) {
    return "child " + a.join() + " " + (Buffer.prototype.toString as any).apply(this, a);
  },
});
reader.buffer = child;
console.log(reader.text(2), attempt(() => child.utf8Slice(1, 3)));

// An argument that changes the member runs the one read before it.
const victim: any = Buffer.from("victim of its argument");
const shadow = () => {
  victim.toString = () => "shadow";
  return 1;
};
console.log(victim.toString("utf8", shadow(), 5), victim.toString("utf8", 1, 5));
delete victim.toString;
console.log(victim.toString("utf8", 1, 5));
const second: any = Buffer.from("a second one");
const narrow = () => {
  second.subarray = () => "shadow";
  return 1;
};
console.log(attempt(() => second.subarray(narrow(), 5)), attempt(() => second.subarray(1, 5)));

// Many strings and views: a collection runs between them. Before
// the writes to Buffer.prototype, which end the direct calls.
let total = 0;
const kept: any[] = [];
const wide = Buffer.from("0123456789é中文 abcdefghij".repeat(40));
for (let i = 0; i < 60000; i++) {
  const at = i % 900;
  total += wide.toString("utf8", at, at + 1 + (i % 40)).length + wide.subarray(at, at + 9).length;
  total += Buffer.from("temporary " + i).toString("latin1", 3, 14).length;
  if (i % 3000 === 0) kept.push(wide.slice(at, at + 5), wide.toString("ascii", at, at + 6), wide.readBigInt64LE(at));
}
console.log(total, kept.map(String).join());

const P: any = Buffer.prototype;
const saved = { toString: P.toString, slice: P.slice, subarray: P.subarray, utf8Slice: P.utf8Slice };
reader.buffer = Buffer.from("a replaced prototype member");
for (const name of ["toString", "slice", "utf8Slice"] as const) {
  P[name] = function (...a: any[]) {
    return "patched " + name + " " + a.join() + " " + this.length;
  };
  console.log(name, reader.text(3), reader.bytes(3), reader.view(3), attempt(() => reader.buffer.utf8Slice(0, 3)));
  P[name] = saved[name];
}
P.subarray = (...a: any[]) => "patched subarray " + a.join();
console.log(reader.text(3), reader.view(3));
P.subarray = saved.subarray;
console.log(reader.text(3), reader.bytes(3), reader.view(3));
