// UTF-16LE searches compare 2-byte code units: a match starts at an even byte,
// for a string needle and for a Buffer / Uint8Array needle alike.
import { Buffer } from "node:buffer";

const run = (f: () => unknown): unknown => {
  try {
    return f();
  } catch (e: any) {
    return e.code || e.name;
  }
};

const le = (s: string) => Buffer.from(s, "utf16le");
const haystacks: [string, Buffer][] = [
  ["misaligned", Buffer.from([0x00, 0x61, 0x00, 0x62, 0x00, 0x61, 0x00, 0x61, 0x00])],
  ["aligned", le("abcabc")],
  ["odd length", Buffer.from([0x61, 0x00, 0x62, 0x00, 0x61])],
  ["one byte", Buffer.from([0x61])],
  ["empty", Buffer.alloc(0)],
];
const needles: [string, any][] = [
  ["string a", "a"],
  ["string b", "b"],
  ["string ab", "ab"],
  ["string empty", ""],
  ["buffer a", le("a")],
  ["buffer ab", le("ab")],
  ["uint8array a", new Uint8Array([0x61, 0x00])],
  ["swapped a", Buffer.from([0x00, 0x61])],
  ["1 byte", Buffer.from([0x61])],
  ["3 bytes", Buffer.from([0x61, 0x00, 0x62])],
  ["buffer empty", Buffer.alloc(0)],
];
const offsets = [undefined, NaN, 0, 1, 2, 3, 4, 5, 7, 8, 9, 20, -1, -2, -3, -4, -9, -20];

for (const [hayName, hay] of haystacks) {
  for (const [needleName, needle] of needles) {
    const row = (method: "indexOf" | "lastIndexOf" | "includes") =>
      offsets.map((o) => run(() => hay[method](needle, o, "ucs2"))).join(" ");
    console.log(hayName, "|", needleName);
    console.log("  indexOf", row("indexOf"));
    console.log("  lastIndexOf", row("lastIndexOf"));
    console.log("  includes", row("includes"));
  }
}

const hay = Buffer.from([0x00, 0x61, 0x00, 0x62, 0x62, 0x00]);
for (const enc of ["ucs2", "ucs-2", "utf16le", "utf-16le", "UCS2", "Utf16LE"] as any[]) {
  console.log(
    enc,
    hay.indexOf(le("a"), 0, enc),
    hay.indexOf(le("a"), enc),
    hay.lastIndexOf(le("a"), enc),
    hay.includes(le("a"), enc),
    hay.indexOf("a", enc),
    hay.indexOf(le("b"), 0, enc),
    hay.lastIndexOf("b", undefined, enc),
    hay.includes(le("b"), enc),
  );
}

// The encoding of a Buffer needle only selects the unit size, so any other
// name, known or not, searches by byte.
for (const enc of ["hex", "latin1", "utf8", "nope"] as any[]) {
  console.log(enc, run(() => hay.indexOf(le("a"), 0, enc)), run(() => hay.indexOf(0x62, 0, enc)));
}
console.log("number", hay.indexOf(0x61, 0, "ucs2"), hay.lastIndexOf(0x61, undefined, "ucs2"));
console.log("bad string encoding", run(() => hay.indexOf("a", 0, "nope" as any)));
