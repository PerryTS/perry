// A plain Uint8Array searches by element: only an integral number in 0..=255
// can match, and an extra argument is not an encoding.
const u8 = new Uint8Array([0x61, 0x00, 0x62, 0x00, 0x61, 0x00]);
const needles: [string, unknown][] = [
  ["byte", 0x61],
  ["zero", 0],
  ["negative zero", -0],
  ["wrapped byte", 0x161],
  ["fraction", 97.5],
  ["negative", -159],
  ["NaN", NaN],
  ["string", "a"],
  ["view", new Uint8Array([0x61, 0x00])],
  ["undefined", undefined],
];
for (const [label, needle] of needles) {
  const n = needle as number;
  console.log(
    label,
    u8.indexOf(n),
    u8.lastIndexOf(n),
    u8.includes(n),
    (u8 as any).indexOf(n, 0, "ucs2"),
    (u8 as any).lastIndexOf(n, 5, "ucs2"),
    (u8 as any).includes(n, 0, "ucs2"),
  );
}
console.log("from index", u8.indexOf(0x61, 1), u8.lastIndexOf(0x61, 3), u8.includes(0x61, 5));
console.log("no args", (u8 as any).indexOf(), (u8 as any).includes());
