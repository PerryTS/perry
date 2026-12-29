// startsWith and endsWith compare UTF-16 code units: a position between the two
// halves of a pair is no character boundary, and one half of a pair is a match.
const subjects: string[] = ["😀ab", "a😀b", "é😀é😀z", "😀😀", "\uDE00😀\uD83D", "ab"];
const needles = ["", "a", "ab", "b", "é", "z", "😀", "\uD83D", "\uDE00", "\uDE00a", "a\uD83D", "\uDE00\uD83D", "\uDE00😀"];
for (const s of subjects) {
  for (const needle of needles) {
    let line = `${s.startsWith(needle)} ${s.endsWith(needle)} |`;
    for (let pos = -1; pos <= s.length + 1; pos++) {
      line += ` ${s.startsWith(needle, pos) ? "s" : "-"}${s.endsWith(needle, pos) ? "e" : "-"}`;
    }
    console.log(JSON.stringify(s), JSON.stringify(needle), line);
  }
}
console.log("😀ab".startsWith("ab", 1), "😀ab".endsWith("😀", 1), "😀ab".includes("ab", 1), "😀ab".indexOf("ab", 1));
