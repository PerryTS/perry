// matchesGlob as Node's bundled minimatch answers: extglob arms that contain `[|]`,
// nested extglobs and their leading-dot and non-empty arms, a negative extglob nested
// in another or followed by more pattern, empty extglobs and empty arms, a group left
// open around a closed one, a negative extglob whose last arm ends empty, a star run
// before an extglob, unclosed classes and astral class members, unfinished and nested
// negative extglobs at a leading dot, globstar sections, NUL text around braces,
// extreme brace ranges and the brace length limit, `//?/C:` drive roots and duplicate
// folded alternatives, one UTF-16 unit per `?`, lone surrogates, an infinite range, and
// the errors for an over-long pattern, a regular expression too large and braces nested
// too deep.
import * as path from "node:path";

for (const [subject, pattern] of [
  ["a|b", "@(a[|]b|c)"],
  ["|", "@([|]|x)"],
  ["d", "@(a|@(b|@(c|@(d))))"],
  ["wxb", "@(w!(x)|q)b"],
  ["wyb", "@(w!(x)|q)b"],
  ["@()", "@()"],
  ["x", "@()"],
  ["[x", "[*"],
  ["[ab", "[@(a|b)b"],
  ["x\0oA", "x\0o{A,B}"],
  ["2", "{1..3..-9223372036854775808}"],
  ["9223372036854775807", "{9223372036854775807..9223372036854775807}"],
  ["\u{1F600}", "?"],
  ["\u{1F600}", "??"],
  ["a\uD800", "a*"],
  ["\uDC00", "?"],
  ["\uD800", "\uD800"],
  ["\uD800", "\uD801"],
  ["\uD800", "[[:alpha:]]"],
  ["a", "!(a)*"],
  ["ab", "!(a)*"],
  ["a", "!(a|b)*"],
  ["xa", "x!(a)*"],
  ["x", "!(*)x"],
  ["a", "@(!(a)*)"],
  ["a", "!(b)!(a)*"],
  ["\u{1F600}", "[\u{1F600}]"],
  ["a\u{1F600}", "[[:alpha:]]?"],
  ["\uE000", "\uD800"],
  [".(", "?("],
  ["x/a/b/c/d", "**/a/b/**/c/**/d"],
  ["a/b/c/x/d", "**/a/b/**/c/**/d"],
  [".x", "@(!(a)x|z)"],
  ["z.x", "+(!(a)x|z)"],
  ["", "@(a|)"],
  ["x(@(a)", "?(@(a)"],
  ["?(@()", "?(@()"],
  ["+(@(a|b)", "+(@(a|b)"],
  ["q.x", "!(a)@(?x)"],
  ["a", "!(a)@()"],
  ["b", "!(a)@()"],
  ["", "!(a)@()"],
  [")", "!()@()"],
  ["bc", "!(a)@()c"],
  ["1000000000000000100", "{1000000000000000128..1000000000000000128}"],
  [".x", "@(@(*)|z)"],
  ["x", "@(@(*)|z)"],
  [".x", "+(@(*))"],
  ["", "@(*)"],
  ["a/", "a/@(*)"],
  ["a", "**()"],
  ["a", "!(a|)"],
  ["b", "!(@(b))"],
  ["a", "@(!(?|))"],
  ["a", "!(!(@(a)))"],
  ["aa", "!(!()*)@(!(+())?()*)"],
  ["", "@(@(|)|a)"],
  ["a", "@(@(|)|a)"],
  ["", "@(?(a)|b)"],
  ["c", "@(?(a)|b)c"],
  ["", "*(?(a)|b)"],
] as const) {
  console.log(JSON.stringify(subject), JSON.stringify(pattern), path.posix.matchesGlob(subject, pattern));
}
console.log("win32 //?/C:", path.win32.matchesGlob("//?/C:/a.txt", "c:/*.txt"), path.win32.matchesGlob("//?/c:/src/a.ts", "C:/src/*.ts"));
console.log("win32 folded drive", path.win32.matchesGlob("x.ts/..\\c:/b", "C:/{a,b}"), path.win32.matchesGlob("x.ts/..\\c:/b", "C:/b"), path.win32.matchesGlob("x/../c:/b", "C:/{./b,b}"));
const wide = "\u00e9".repeat(30000);
const nuls = "\0".repeat(30000);
console.log("brace UTF-16 limit", path.posix.matchesGlob(wide + "100", wide + "{1..100}"), path.posix.matchesGlob(nuls + "100", nuls + "{1..100}"));
try { path.posix.matchesGlob("a", "x".repeat(65537)); } catch (e: any) { console.log("long:", e.name, e.message); }
try { path.posix.matchesGlob("bbb", "!(a)".repeat(16)); } catch (e: any) { console.log("large:", e.name); }
console.log("nested adopted extglobs", ["@(", "+(", "*("].map((k) => path.posix.matchesGlob("a", k.repeat(200) + "a" + ")".repeat(200))));
console.log("adopted extglobs at 127 and 128", [127, 128].map((n) => path.posix.matchesGlob("a", "@(".repeat(n) + "a" + ")".repeat(n))));
const nines = "9".repeat(310);
console.log("infinite range", path.posix.matchesGlob("Infinity", `{${nines}..${nines}}`));
// Node overflows its stack and Perry stops at its depth bound; both throw.
try {
  path.posix.matchesGlob("a", "{".repeat(12000) + "a,b" + "}".repeat(12000));
  console.log("deep braces: matched");
} catch {
  console.log("deep braces: threw");
}
// Node overflows its stack on both; Perry answers or throws, and either way the process
// goes on.
for (const [name, pattern] of [
  ["deep extglobs", "@(".repeat(20000) + "a" + ")".repeat(20000)],
  ["sibling braces", "{" + "{a},".repeat(12000) + "b}"],
] as const) {
  try {
    path.posix.matchesGlob("a", pattern);
  } catch {}
  console.log(name, "survived");
}
