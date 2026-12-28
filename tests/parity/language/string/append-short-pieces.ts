// `s += piece` with pieces that fit in a word: the text, the length and the
// strings read before the append, for every way the buffer can look.
function build(pieces: string[], rounds: number): string {
  let s = "";
  for (let i = 0; i < rounds; i++) s += pieces[i % pieces.length];
  return s;
}
function sum(s: string): number {
  let h = 0;
  for (let i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) | 0;
  return h;
}
const sets: string[][] = [
  ["x"],
  ["", "a", "bc", "def", "ghij", "klmno"],
  ["é", "a", "€", "z"],
  JSON.parse('["\\u00e9","ab","\\u20ac","\\u0000"]'),
  ["\ud83d", "\ude00", "a"],
  ["a", "\ud83d", "b", "\ude00"],
  ["a piece longer than a word", "x", "yz"],
];
for (const set of sets) {
  for (const rounds of [0, 1, 2, 5, 31, 32, 33, 1000]) {
    const s = build(set, rounds);
    console.log(set.length, rounds, s.length, sum(s), s.isWellFormed());
  }
}

// A string read before the append keeps its text.
const kept: string[] = [];
let held = "start of a text ";
for (let i = 0; i < 40; i++) {
  held += "ab";
  if (i % 5 === 0) kept.push(held);
}
console.log(kept.map((k) => k.length).join(), kept[3], held.length);

// The piece changes the text it is appended to.
let outer = "0123456789 0123456789 ";
function touch(): string {
  outer += "in";
  return "out";
}
for (let i = 0; i < 3; i++) outer += touch();
console.log(outer);

// A piece that is a text still growing in a property.
const box = { text: "" };
let all = "local text: ";
for (let i = 0; i < 300; i++) {
  box.text += "piece " + i;
  if (i % 50 === 49) all += box.text;
}
console.log(all.length, sum(all));

// A declared type that does not hold.
const odd: string[] = JSON.parse('[1, null, "x", true, {"a": 1}, [2, 3]]');
let mixed = "a text to append to ";
for (const o of odd) mixed += o;
console.log(mixed);

console.log(JSON.stringify(build(['"', "\\", "\n", "a"], 9)));
