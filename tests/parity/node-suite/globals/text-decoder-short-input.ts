// @ts-nocheck
// Input of every length around the one that is decoded from a copy, from every
// kind of source.
const text = "aé€😀-The quick brown fox jumps over the lazy dog. ".repeat(6);
const bytes = new TextEncoder().encode(text);
const decoder = new TextDecoder();
let same = 0;
for (let n = 0; n <= bytes.length; n++) {
  const part = bytes.slice(0, n);
  const a = decoder.decode(part);
  const b = decoder.decode(bytes.subarray(0, n));
  const c = decoder.decode(part.buffer);
  const d = decoder.decode(new DataView(part.buffer));
  if (a === b && b === c && c === d) same++;
}
console.log(same === bytes.length + 1, decoder.decode(bytes) === text);
for (const n of [0, 1, 2, 3, 126, 127, 128, 129, 130]) console.log(n, JSON.stringify(decoder.decode(bytes.subarray(0, n)).slice(-4)));

const wide = new Uint16Array([0x41, 0x20ac, 0xd83d, 0xde00, 0xd800]);
console.log(JSON.stringify(new TextDecoder("utf-16le").decode(wide)), JSON.stringify(new TextDecoder("latin1").decode(wide)));
console.log(JSON.stringify(decoder.decode(new Uint8Array([0xef, 0xbb, 0xbf, 0x41]))), JSON.stringify(new TextDecoder("utf-8", { ignoreBOM: true }).decode(new Uint8Array([0xef, 0xbb, 0xbf, 0x41]))));

const stream = new TextDecoder();
let whole = "";
for (let i = 0; i < bytes.length; i += 5) whole += stream.decode(bytes.subarray(i, i + 5), { stream: true });
whole += stream.decode();
console.log(whole === text);

const show = (label, fn) => {
  try {
    console.log(label, JSON.stringify(fn()));
  } catch (error) {
    console.log(label, error.name, error.code);
  }
};
const strict = new TextDecoder("utf-8", { fatal: true });
for (const n of [3, 200]) {
  const bad = new Uint8Array(n).fill(97);
  bad[n - 1] = 0xff;
  show(`bad ${n}`, () => decoder.decode(bad).slice(-2));
  show(`bad ${n}, fatal`, () => strict.decode(bad));
}
for (const value of [null, 5, "text", [1, 2], {}]) show(`not bytes ${JSON.stringify(value)}`, () => decoder.decode(value));
const shared = new Uint8Array(new SharedArrayBuffer(4));
shared.fill(98);
show("shared", () => decoder.decode(shared));

// decode(subarray(..)) at one site: the order of the steps, and every way to
// be something else than the built-in view.
const log = [];
const note = (label, value) => (log.push(label), value);
const from = new Uint8Array(200).fill(99);
show("two arguments", () => decoder.decode(from.subarray(3, 9)));
show("one argument", () => decoder.decode(from.subarray(195)));
show("no argument", () => decoder.decode(from.subarray()).length);
show("negative", () => decoder.decode(from.subarray(-3, -1)));
show("empty", () => decoder.decode(from.subarray(5, 5)));
show("conversions", () => decoder.decode(from.subarray({ valueOf: () => note("begin", 1) }, { valueOf: () => note("end", 4) })));
show("a conversion that writes", () => decoder.decode(from.subarray(0, { valueOf: () => ((from[0] = 100), 3) })));
let missing: Uint8Array = null;
show("null", () => decoder.decode(missing.subarray(note("not evaluated", 0), 2)));
missing = undefined;
show("undefined", () => decoder.decode(missing.subarray(note("not evaluated", 0), 2)));
const mine: Uint8Array = new Uint8Array([97, 98, 99]);
mine.subarray = function (a, b) {
  note(`own ${a} ${b} ${this === mine}`);
  return new Uint8Array([120, 121]);
};
show("own subarray", () => decoder.decode(mine.subarray(1, 2)));
class Loud extends Uint8Array {
  subarray(a, b) {
    note("class");
    return super.subarray(a, b);
  }
}
const loud: Uint8Array = new Loud(4).fill(101);
show("class", () => decoder.decode(loud.subarray(1, 3)));
const words: Uint16Array = new Uint16Array([0x6261, 0x6463, 0x6665]);
show("wider elements", () => decoder.decode(words.subarray(1, 3)));
const node: Uint8Array = Buffer.from("a buffer");
show("Buffer", () => decoder.decode(node.subarray(2)));
show("fatal", () => strict.decode(new Uint8Array([97, 0xff, 98]).subarray(0, 2)));
const parts: Uint8Array = new TextEncoder().encode("€€");
const slow = new TextDecoder();
show("in the middle of a stream", () => slow.decode(parts.subarray(0, 2), { stream: true }) + slow.decode(parts.subarray(2, 6)));
let kept = [];
for (let i = 0; i < 30000; i++) kept[i % 500] = decoder.decode(bytes.subarray(0, 100 + (i % 60)));
console.log(new Set(kept.map((t) => t.length)).size, kept.every((t) => text.startsWith(t.slice(0, 90))));
const before = Uint8Array.prototype.__proto__.subarray;
Uint8Array.prototype.__proto__.subarray = function (...a) {
  note(`replaced ${a.length}`);
  return before.apply(this, a);
};
show("replaced", () => decoder.decode(from.subarray(1, 4)));
Uint8Array.prototype.__proto__.subarray = before;
console.log(log.join(","));
