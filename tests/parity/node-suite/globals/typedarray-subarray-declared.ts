// @ts-nocheck
// subarray of a receiver declared as a Uint8Array, alone and decoded at once:
// every kind of array that can arrive there, also after its buffer has
// changed. Nothing here touches a prototype or a species, so each call that
// may take the short way does.

const show = (label, fn) => {
  try {
    const v = fn();
    console.log(label, v.constructor.name, v.length, v.byteOffset, Array.from(v).join(","));
  } catch (error) {
    console.log(label, "throws", error.constructor.name);
  }
};
const decoder = new TextDecoder();
const piece = (a: Uint8Array, begin: number, end: number) => a.subarray(begin, end);
const rest = (a: Uint8Array, begin: number) => a.subarray(begin);
const read = (a: Uint8Array, begin: number, end: number) => decoder.decode(a.subarray(begin, end));
const attempt = (label, fn) => {
  try { console.log(label, JSON.stringify(fn())); } catch (error) { console.log(label, "throws", error.constructor.name); }
};
const letters = (length, options) => {
  const buffer = new ArrayBuffer(length, options);
  new Uint8Array(buffer).forEach((_, i, all) => { all[i] = 97 + i; });
  return buffer;
};
const node = Buffer.from(letters(11));
const cut = letters(12, { maxByteLength: 24 });
const long = new Uint8Array(cut, 2), six = new Uint8Array(cut, 4, 6);
const lost = new Uint8Array(letters(8));
const viewOfLost = new Uint8Array(lost.buffer, 2, 4);
structuredClone(lost.buffer, { transfer: [lost.buffer] });
const kinds = { plain: new Uint8Array(letters(8)), node, long, six, lost, viewOfLost, shared: new Uint8Array(new SharedArrayBuffer(8)), empty: new Uint8Array(0) };
const each = (when) => {
  for (const [name, a] of Object.entries(kinds)) {
    for (const [begin, end] of [[0, 0], [1, 3], [-3, -1], [-100, 2], [2, 100], [5, 2], [NaN, 1.9]]) {
      show(`${when} ${name} ${begin} ${end}`, () => piece(a, begin, end));
      attempt(`${when} ${name} ${begin} ${end} read`, () => read(a, begin, end));
    }
    show(`${when} ${name} rest`, () => rest(a, 1));
  }
};
each("born");
console.log(Buffer.isBuffer(piece(node, 0, 5)), Buffer.isBuffer(rest(node, 6)), rest(node, 6).toString());
const tail = rest(long, 1), fixedTail = rest(six, 1), head = piece(long, 0, 3);
for (const size of [24, 9, 5, 3, 0, 12]) {
  cut.resize(size);
  console.log(size, tail.length, fixedTail.length, head.length, tail.byteOffset, fixedTail.byteOffset);
  each(String(size));
}
