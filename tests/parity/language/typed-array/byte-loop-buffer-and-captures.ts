// A counted byte loop gives the same bytes for a Uint8Array, a Buffer and
// their views, for captured tables and masks, and for each case that has to
// leave the fast copy: short tables, odd masks, overlap, detach and resize.
function refill(b: Uint8Array, t: Uint8Array): number {
  for (let i = 0; i < b.length; i++) b[i] = t[b[i] & 63];
  return b[1];
}
const seed = (b: Uint8Array) => {
  for (let i = 0; i < b.length; i++) b[i] = i * 7 + 3;
  return b;
};
const show = (label: string, b: Uint8Array) => console.log(label, Array.from(b).join(","));

const table = Uint8Array.from("useandom-26T198340PX75pxJACKVERYMINDBUSHWOLF_GQZbfghjklqvwyzrict", (c: any) =>
  c.charCodeAt(0),
);
const tableBuffer = Buffer.from(table);

for (const [name, make] of [
  ["u8", (n: number) => new Uint8Array(n)],
  ["alloc", (n: number) => Buffer.alloc(n)],
  ["unsafe", (n: number) => Buffer.allocUnsafe(n)],
  ["subarray", (n: number) => Buffer.alloc(n + 8).subarray(4, 4 + n)],
  ["u8 view", (n: number) => new Uint8Array(new ArrayBuffer(n + 8), 3, n)],
] as [string, (n: number) => Uint8Array][]) {
  const a = seed(make(12));
  console.log(name, refill(a, table));
  show(name, a);
  const b = seed(make(12));
  refill(b, tableBuffer);
  show(name + " / buffer table", b);
}

// Tables too short for the mask read undefined, which stores 0.
const short = seed(Buffer.alloc(12));
refill(short, Buffer.from([1, 2, 3]));
show("short table", short);

// One Buffer in both places, and two overlapping views.
const self = seed(Buffer.alloc(70));
refill(self, self);
show("self", self);
const wide = seed(Buffer.alloc(80));
refill(wide.subarray(2, 20), wide.subarray(0, 64));
show("overlap", wide);

// An own `length` and an own index-like name of a Buffer.
const named: any = seed(Buffer.alloc(6));
Object.defineProperty(named, "length", { value: 3 });
refill(named, table);
console.log("own length", named[0], named[2], named[3], named[5]);
const extra: any = seed(Buffer.alloc(6));
extra.note = "kept";
refill(extra, table);
console.log("own name", extra.note, extra[5]);

// A subclass and a relinked Buffer keep their bytes.
class Bytes extends Uint8Array {}
const sub = seed(new Bytes(6));
refill(sub, table);
show("subclass", sub);
const relinked: any = seed(Buffer.alloc(6));
Object.setPrototypeOf(relinked, Uint8Array.prototype);
refill(relinked, table);
show("relinked", relinked);

// Not a typed array at all.
const fake: any = { length: 3, 0: 1, 1: 2, 2: 3 };
refill(fake, table);
console.log("fake", JSON.stringify(fake));

// Out of range, negative and fractional indices of a Buffer.
function shift(dst: Uint8Array, src: Uint8Array, from: number, n: number) {
  for (let i = 0; i < n; i++) dst[from + i] = src[i];
}
for (const from of [0, 2, 6, -2, 0.5, NaN]) {
  const d: any = Buffer.alloc(8);
  shift(d, table, from, 4);
  console.log("shift", from, Array.from(d).join(","), Object.keys(d).length, d[-1], d["0.5"]);
}

// Captured receiver, table and mask.
function reader(pool: Uint8Array, t: Uint8Array, m: any) {
  return (n: number) => {
    let s = 0;
    for (let i = 0; i < n; i++) s = s * 3 + (t[pool[i] & m] | 0);
    return s;
  };
}
const pool = seed(Buffer.alloc(16));
const poolU8 = seed(new Uint8Array(16));
for (const m of [63, 0, 15, 64, 255, -1, 7.9, NaN, "31", null, undefined, 2 ** 32 + 5, { valueOf: () => 7 }]) {
  console.log("mask", String(m), reader(pool, table, m)(16), reader(poolU8, tableBuffer, m)(16), reader(pool, table, m)(20));
}

// A captured binding that changes between calls, and inside the loop.
function changing() {
  let t: Uint8Array = table;
  let m = 63;
  const read = () => {
    let s = "";
    for (let i = 0; i < 6; i++) s += t[pool[i] & m] + " ";
    return s;
  };
  const step = () => {
    let s = "";
    for (let i = 0; i < 6; i++) {
      s += t[i & m] + " ";
      m = m >> 1;
    }
    return s;
  };
  console.log("before", read());
  t = tableBuffer.subarray(1);
  m = 31;
  console.log("after", read());
  console.log("inside", step(), m);
}
changing();

// A captured binding read before its declaration ran.
function early() {
  const f = () => {
    let s = 0;
    for (let i = 0; i < 4; i++) s += late[i & 3];
    return s;
  };
  try {
    console.log(f());
  } catch (e: any) {
    console.log("early", e.name);
  }
  const late = Uint8Array.of(1, 2, 3, 4);
  console.log("late", f());
}
early();

// A captured store target.
function writer(dst: Uint8Array, src: Uint8Array) {
  return (n: number) => {
    for (let i = 0; i < n; i++) dst[i] = src[i & 7] + 1;
  };
}
const out = Buffer.alloc(12);
writer(out, table)(12);
show("captured store", out);
const both = seed(Buffer.alloc(12));
writer(both, both)(12);
show("captured alias", both);

// Detached and resizable storage behind a Buffer.
const ab = new ArrayBuffer(16);
const over = seed(Buffer.from(ab));
const readOver = reader(over, table, 63);
console.log("attached", readOver(4));
structuredClone(ab, { transfer: [ab] });
console.log("detached", over.length, readOver(4), refill(over, table));
const rab = new ArrayBuffer(8, { maxByteLength: 16 });
const grown = seed(Buffer.from(rab));
const readGrown = reader(grown, table, 63);
console.log("resizable", readGrown(8));
rab.resize(4);
console.log("shrunk", readGrown(8));
rab.resize(16);
refill(grown, table);
show("grown", new Uint8Array(rab));
