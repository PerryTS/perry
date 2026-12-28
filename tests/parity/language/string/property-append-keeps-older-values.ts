// A long chain of `+=` on every kind of property. A value that was read before
// an append never changes, whoever appends to it afterwards.
const piece = "0123456789";

class Holder {
  text = "";
  #hidden = "";
  static shared = "";
  add(s: string) { this.text += s; this.#hidden += s; Holder.shared += s; }
  get hidden() { return this.#hidden; }
}

const object: any = { s: "", inner: { list: ["", ""] } };
const holder = new Holder();
const key = ["s"].join("");
const kept: [string, number][] = [];
for (let i = 0; i < 400; i++) {
  const p = piece + (i % 7);
  object.s += p;
  object[key] += "k";
  object.inner.list[1] += p;
  object.s = object.s + "e";
  holder.add(p);
  if (i % 37 === 0) {
    for (const v of [object.s, object.inner.list[1], holder.text, holder.hidden, Holder.shared]) kept.push([v, v.length]);
  }
}
let sum = 0;
for (const [v, n] of kept) {
  if (v.length !== n) console.log("changed", v.length, n);
  for (let i = 0; i < n; i += 11) sum = (sum * 31 + v.charCodeAt(i)) % 1000003;
  if (!v.endsWith("k" + "e") && !/\d$/.test(v)) console.log("wrong end", v.slice(-5));
}
console.log(kept.length, sum, object.s.length, holder.text === holder.hidden, holder.text === Holder.shared);

// Two values continue the same text, and one appends to itself.
const base = { s: "x".repeat(300) };
for (let i = 0; i < 6; i++) base.s += "b" + i;
const left = { s: base.s }, right = { s: base.s };
for (let i = 0; i < 20; i++) { left.s += "L" + i; right.s += "R" + i; }
console.log(base.s.slice(300), left.s.slice(300), right.s.slice(300));
const twice = { s: base.s };
for (let i = 0; i < 5; i++) twice.s += twice.s;
console.log(twice.s.length, twice.s === base.s.repeat(32), twice.s.lastIndexOf("b0"));

// The halves of a pair arrive in two appends.
const pairs = { s: "p".repeat(300) };
for (let i = 0; i < 8; i++) { pairs.s += "\ud83d"; pairs.s += "\ude00"; pairs.s += "é"; }
console.log(pairs.s.length, [...pairs.s].length, pairs.s.codePointAt(300)!.toString(16), pairs.s.isWellFormed(), pairs.s.slice(-3));
pairs.s += "\ud83d";
console.log(pairs.s.isWellFormed(), pairs.s.charCodeAt(pairs.s.length - 1).toString(16));

// Numbers, empty strings and objects as pieces.
const mixed: any = { s: "m".repeat(300) };
for (let i = 0; i < 6; i++) { mixed.s += i; mixed.s += ""; mixed.s += i / 4; mixed.s += null; mixed.s += { toString: () => "<" + mixed.s.length + ">" }; }
console.log(mixed.s.slice(300));
