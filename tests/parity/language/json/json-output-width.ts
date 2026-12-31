// The width of the text `JSON.stringify` returns: its length and its characters
// where the first wide one comes late, early, or only escaped.
const lone = JSON.parse('"\\ud800"') as string;
const samples: Record<string, unknown> = {
  empty: "",
  ascii: "a".repeat(40),
  "ascii, long": "a".repeat(100_000),
  "wide last": "a".repeat(100_000) + "\u4e2d",
  "wide first": "\u4e2d" + "a".repeat(100_000),
  "latin1": "caf\u00e9",
  edges: "\u007f\u0080\u07ff\u0800\uffff",
  pairs: "\u{1f600}".repeat(5),
  "half a pair": lone,
  "half a pair, wide": "\u4e2d" + lone + "\u4e2d",
  "half a pair as key": { [lone + "\u4e2d"]: "\udc00" },
  escapes: '"\\\u0000\n\u2028',
  "1 MB ascii": "x".repeat(1 << 20),
  "1 MB wide": "\u4e2d\u6b63\u8def".repeat(120_000),
  "1 MB, wide last": "x".repeat(1 << 20) + "\u{1f600}",
  "1 MB in rows": Array.from({ length: 9_000 }, (_, i) => ({ i, name: "\u8def" + i, tail: "x".repeat(80) })),
  "just below 512 KiB": "x".repeat(512 * 1024 - 5) + "\u00e9",
  "just at 512 KiB": "x".repeat(512 * 1024 - 4) + "\u00e9",
};
const units = (s: string) => {
  let h = 0;
  const step = Math.max(1, Math.floor(s.length / 5_000));
  for (let i = 0; i < s.length; i += step) h = (Math.imul(h, 31) + s.charCodeAt(i)) | 0;
  return h;
};
const show = (name: string, s: string) =>
  console.log(
    name, s.length, units(s), s.isWellFormed(), Buffer.byteLength(s), s.charCodeAt(s.length - 2), s.at(-3),
    s.lastIndexOf("\u4e2d"), s === JSON.stringify(JSON.parse(s)), (s + "\u8def").length,
  );
for (const [name, value] of Object.entries(samples)) {
  show(name, JSON.stringify(value));
  show(name + ", in a list", JSON.stringify([value, 1]));
  const spaced = JSON.stringify([value], null, " \u4e2d");
  console.log(name, "spaced", spaced.length, units(spaced), Buffer.byteLength(spaced));
  const replaced = JSON.stringify({ value }, (_, v) => (v === 1 ? "\u6b63" : v));
  console.log(name, "replaced", replaced.length, units(replaced), Buffer.byteLength(replaced));
}

// `toJSON`, getters and a replacer that serialize something else meanwhile.
const inner = (text: string) => JSON.stringify([text]).length;
const nested = {
  get wide() { return "\u4e2d" + inner("a".repeat(3_000)); },
  plain: { toJSON: (key: string) => key + inner("\u6b63".repeat(3_000)) },
  date: new Date(0),
};
show("nested", JSON.stringify(nested));
show("a plain one after it", JSON.stringify({ a: "b" }));

// A throw leaves nothing behind for the next text.
for (const bad of [
  { a: "\u4e2d", get b(): never { throw new Error("getter"); } },
  { a: "\u4e2d", b: { toJSON() { throw new Error("toJSON"); } } },
  { a: "\u4e2d", b: 1n },
]) {
  try {
    JSON.stringify(bad);
  } catch (error) {
    console.log((error as Error).name, JSON.stringify("after").length);
  }
}

// Texts the program keeps are not written over by later ones.
const kept: string[] = [];
for (let i = 0; i < 60; i++) kept.push(JSON.stringify((i % 2 ? "\u4e2d" : "abc").repeat(200_000) + i));
console.log(kept.every((s, i) => s === `"${(i % 2 ? "\u4e2d" : "abc").repeat(200_000)}${i}"`));
