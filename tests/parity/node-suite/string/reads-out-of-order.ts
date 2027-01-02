// Single characters of strings that are not ASCII, read in every order: from
// the end, from both ends in turn, at a fixed distance, and far apart.
const hash = (h: number, c: number) => (h * 31 + c) & 0xffffff;

function fromEnd(s: any) {
  let a = 0, b = 0, c = 0, d = 0;
  for (let i = s.length - 1; i >= 0; i--) a = hash(a, s.charCodeAt(i));
  for (let i = s.length - 1; i >= 0; i--) b = hash(b, s.codePointAt(i));
  for (let i = s.length - 1; i >= 0; i--) c = hash(c, s[i].charCodeAt(0));
  for (let i = s.length - 1; i >= 0; i -= 20) d = hash(d, s.charAt(i).charCodeAt(0) + s.at(i - s.length).charCodeAt(0));
  return [a, b, c, d];
}
function inTurn(s: any) {
  const n = s.length;
  let a = 0, b = 0, c = 0, d = 0;
  for (let i = 0, j = n - 1; i <= j; i++, j--) a = hash(a, s.charCodeAt(i) * 3 + s.charCodeAt(j));
  for (let i = 0; i < n; i++) b = hash(b, s.charCodeAt(i) * 3 + s.charCodeAt((i + 50) % n));
  for (let i = 0; i < n; i++) c = hash(c, s.charCodeAt(i) + s.charCodeAt((i + (n >> 1)) % n) * 3 + s.charCodeAt((i + 300) % n) * 5);
  for (let i = 0; i < n; i++) d = hash(d, s.charCodeAt((i * 7919) % n));
  return [a, b, c, d];
}
// A local that gets a new string at each turn.
function locals(lines: string[]) {
  let h = 0;
  for (const line of lines) {
    const text = line + "\u00e9";
    for (let i = text.length - 1; i >= 0; i--) h = hash(h, text.charCodeAt(i));
    h = hash(h, text.charCodeAt(0) + text.charCodeAt(text.length >> 1));
  }
  return h;
}
// The string grows between two reads; the places of the shorter one are gone.
function grown(s: string) {
  let h = 0;
  for (let round = 0; round < 40; round++) {
    s += "x\u{1f600}\u8fb2";
    h = hash(h, s.charCodeAt(s.length - 1) + s.charCodeAt(s.length - 2) * 3 + s.charCodeAt(s.length >> 1));
  }
  return h;
}

const every = "ab\u00e9\u8fb2\u{1f600}z\u{1f601}\u07ff\u0800\u{10ffff}";
const texts: [string, string][] = [
  ["one", "\u00e9"], ["short", every], ["some", every.repeat(9)], ["long", every.repeat(200)],
  ["page", '<div class="row">text &amp; more</div>\n'.repeat(40) + "\u2026"], ["astral", "\u{1f600}".repeat(500)],
  ["halves", ("\ud83d" + every + "\ude00b\ud83d").repeat(60)], ["ascii", "plain text ".repeat(100)],
];
for (const [name, text] of texts) {
  const s = JSON.parse(JSON.stringify(text));
  console.log(name, s.length, ...fromEnd(s), ...inTurn(s));
}
console.log("locals", locals(texts.map(([, text]) => text)));
console.log("grown", grown(""), grown(every.repeat(60)));
for (const i of [-1, 3000, 2400, 1e9, NaN, 0.5]) console.log("index", i, every.repeat(200).charCodeAt(i));
