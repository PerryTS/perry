// slice and subarray of a Buffer whose ArrayBuffer was resized under it.
const ab: any = new (ArrayBuffer as any)(16, { maxByteLength: 32 });
const b = Buffer.from(ab); const fixed = Buffer.from(ab, 4, 8); const tail = Buffer.from(ab, 4);
const S = (n: string, g: () => any) => { try { const v = g(); console.log(n, v && v.length !== undefined ? "len " + v.length + " off " + v.byteOffset + " " + Array.from(v as any).join() : v); } catch (e: any) { console.log(n, e.name, e.code, e.message); } };
for (let i = 0; i < 16; i++) b[i] = i;
for (const sz of [16, 32, 10, 6, 2, 0, 16]) { ab.resize(sz); console.log("-- resize", sz, b.length, fixed.length, fixed.byteOffset, tail.length, tail.byteOffset);
  for (const [n, x] of [["b", b], ["fixed", fixed], ["tail", tail]] as any) { S(n + ".slice()", () => x.slice()); S(n + ".slice(1,3)", () => x.slice(1, 3)); S(n + ".subarray(2)", () => x.subarray(2)); S(n + ".slice(-2)", () => x.slice(-2)); S(n + ".slice(converted)", () => x.slice({ valueOf: () => 1 }, { valueOf: () => 3 })); S(n + ".slice().writeUInt16BE", () => x.slice().writeUInt16BE(258, 0)); S(n + ".subarray(1).readUInt16LE", () => x.subarray(1).readUInt16LE(0)); S(n + ".toString", () => JSON.stringify(x.toString("hex"))); } }

// An index conversion that shrinks the buffer, and one that grows it again.
for (const [from, to] of [[16, 2], [2, 16]]) { ab.resize(from); S(`resize ${from} to ${to} in slice`, () => fixed.slice({ valueOf() { ab.resize(to); return 0; } } as any, 1)); }
