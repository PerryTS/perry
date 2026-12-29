// Position-taking searches on strings long enough to use the runtime's UTF-16
// index, over ASCII, two- and three-byte characters, pairs and lone surrogates.
let seed = 0x2545f491;
function random(n: number): number {
  seed ^= seed << 13;
  seed ^= seed >>> 17;
  seed ^= seed << 5;
  return (seed >>> 0) % n;
}

function build(pieces: string[], count: number): string {
  let out = "";
  for (let i = 0; i < count; i++) out += pieces[random(pieces.length)];
  return out;
}

const plain = ["a", "b", "\n", "é", "漢", "😀"];
const lone = [...plain, "\uD800", "\uDC00"];
const subjects = [build(plain, 40), build(plain, 400), build(lone, 400), "é" + build(["a", "b", "\n"], 600), build(["😀"], 200)];

let hash = 0;
const mix = (v: number) => {
  hash = (Math.imul(hash, 31) + v + 2) | 0;
};

for (const s of subjects) {
  hash = 0;
  const needles = ["", "a", "\n", "é", "漢", "😀", "a\n", "é漢", "zz", "\uD800", "\uDC00", s.slice(50, 62), s.slice(-4)];
  for (const needle of needles) {
    for (let pos = -1; pos <= s.length + 1; pos++) {
      mix(s.indexOf(needle, pos));
      mix(s.lastIndexOf(needle, pos));
      mix(s.includes(needle, pos) ? 1 : 0);
      mix(s.startsWith(needle, pos) ? 1 : 0);
      mix(s.endsWith(needle, pos) ? 1 : 0);
    }
  }
  console.log(s.length, hash);
}

// Forward and backward line scans.
const doc = "# Café\n" + "- [x] an ordinary ascii line here\n".repeat(500) + "漢😀 end\n";
let p = 0;
let q = 0;
let items = 0;
while ((q = doc.indexOf("\n", p)) >= 0) {
  if (doc.startsWith("- [x]", p) && doc.endsWith("here", q)) items += q;
  p = q + 1;
}
let back = 0;
for (q = doc.lastIndexOf("\n"); q > 0; q = doc.lastIndexOf("\n", q - 1)) back += q;
console.log(items, back);
