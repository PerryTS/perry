// Searching for a short text gives what searching for a long one gives: every
// receiver against every short text, from every kind of position.
const long = "/api/v1/content/article/post-7?locale=en&include=relations";
const receivers = [
  "", "a", "ab", "abcab", "aaaaaa", long, long + long, "é", "naïve café?x", "日本語?日本", "😀a😀b", "x\ud83d", "\ude00y",
  "\ud83d\ude00", "a\u0000b\u0000", "undefined null 1 true",
];
let grown = "";
for (let i = 0; i < 40; i++) grown += i % 7 === 0 ? "?" : "ab";
receivers.push(grown);
const texts = [
  "", "?", "a", "b", "ab", "abc", "/api", "/post", "/v1/c", "=", "zz", "é", "ï", "café", "日", "本語", "?日", "😀", "\ud83d",
  "\ude00", "a\u0000", "\u0000", "/api/v1/content",
];
const positions = [-1, 0, 1, 2, 5, 1.7, 1000, NaN, Infinity, -Infinity];
let sum = 0;
for (const s of receivers) {
  const line: unknown[] = [];
  for (const t of texts) {
    const all: unknown[] = [s.indexOf(t), s.lastIndexOf(t), s.includes(t), s.startsWith(t), s.endsWith(t)];
    if (/^[a-z]*$/.test(s + t)) all.push(Math.sign(s.localeCompare(t)));
    for (const p of positions) all.push(s.indexOf(t, p), s.lastIndexOf(t, p), s.includes(t, p), s.startsWith(t, p), s.endsWith(t, p));
    all.push(s.indexOf(t, undefined), s.lastIndexOf(t, undefined), s.endsWith(t, undefined));
    line.push(all.map((v) => (v === true ? "t" : v === false ? "f" : v)).join());
    sum += s.indexOf(t);
  }
  console.log(JSON.stringify(s), s.length);
  for (const [i, all] of line.entries()) console.log("  ", JSON.stringify(texts[i]), all);
}
console.log(sum);

// Texts made at run time, and a text that is no string.
const cut = (from: number, to: number) => long.slice(from, to);
console.log(long.indexOf(cut(30, 31)), long.startsWith(cut(0, 4)), long.includes(cut(5, 7)), long.endsWith(cut(-5, long.length)));
// Every piece of one to four units of a text, half pairs among them, in that text.
for (const s of ["😀a😀b", "é?日本é", "x\ud83dy\ude00", "ab?ab"]) {
  const all: unknown[] = [];
  for (let from = 0; from < s.length; from++) {
    for (let to = from + 1; to <= Math.min(from + 4, s.length); to++) {
      const t = s.slice(from, to);
      all.push(t.length, s.indexOf(t), s.indexOf(t, 1), s.lastIndexOf(t), s.lastIndexOf(t, 2), s.includes(t), s.startsWith(t), s.startsWith(t, from), s.endsWith(t), s.endsWith(t, to));
    }
  }
  console.log(JSON.stringify(s), all.map((v) => (v === true ? "t" : v === false ? "f" : v)).join());
}
console.log("a1b".indexOf(1 as never), "xnull".includes(null as never), "xundefined".indexOf(undefined as never));
const own = { toString: () => "?" };
console.log(long.indexOf(own as never), long.startsWith(own as never));
try {
  long.startsWith(/a/ as never);
} catch (error) {
  console.log((error as Error).name);
}

// A string that is searched while it grows goes on growing.
let text = "";
let found = 0;
for (let i = 0; i < 2000; i++) {
  text += i % 10;
  if (text.endsWith("9")) found += text.indexOf("9") + text.lastIndexOf("89");
}
console.log(text.length, found);
