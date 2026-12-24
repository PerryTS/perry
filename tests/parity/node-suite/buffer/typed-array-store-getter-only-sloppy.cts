// Sloppy code: a store to a getter-only typed-array accessor is ignored,
// no TypeError, no own property, through literal and computed keys alike.
function lit(t: any): string {
  t.length = 1; t.byteLength = 1; t.byteOffset = 1; t.buffer = null;
  return [t.length, t.byteLength, t.byteOffset, t.buffer instanceof ArrayBuffer].join(",");
}
function comp(t: any, k: string): string { t[k] = 1; return k + ":" + (typeof t[k]); }
const keys = ["length", "buffer", "byteLength", "byteOffset"];
for (const t of [new Uint8Array(4), new Float64Array(2), new Int32Array(new ArrayBuffer(16), 4, 2)] as any[]) {
  console.log(lit(t), keys.map((k) => comp(t, k)).join(" "), Object.keys(t).join("|"));
}
const u: any = new Uint16Array(3);
for (let i = 0; i < 3; i++) u["length"] = i;
console.log("loop", u.length, Object.getOwnPropertyNames(u).join("|"));
module.exports = {};
