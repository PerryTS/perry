// A surrogate without its pair, a private-use character and a noncharacter
// stand in the order of their numbers, above every letter.
const sign = (a: string, b: string) => Math.sign(a.localeCompare(b));
const collator = new Intl.Collator("es");
const points = [
  0x61, 0xd800, 0xdfff, 0xe000, 0xfdd0, 0xfdd1, 0xfdef, 0xfffd, 0xfffe, 0xffff,
  0x1fffe, 0xffffe, 0x10fffd, 0x10ffff,
];
for (const a of points) {
  const left = String.fromCodePoint(a);
  const row = points.map((b) => {
    const right = String.fromCodePoint(b);
    return [sign(left, right), Math.sign(collator.compare(left, right)), sign(left + "\ud800", right + "\ud800")].join("");
  });
  console.log(a.toString(16), row.join(" "));
}
// U+FDD1 and the first letter of a script are one unit.
for (const letter of ["a", "\u05d0"]) {
  const unit = "\ufdd1" + letter;
  console.log(sign(unit, "\ud800"), sign("\ud800" + unit, "\ud800" + letter), sign(unit + "\ud800", "\ue000"));
}
// These collations take nothing from the language.
for (const tag of ["da", "da-u-co-emoji", "th-u-co-eor", "th"]) {
  const { compare } = new Intl.Collator(tag);
  const { caseFirst, ignorePunctuation } = new Intl.Collator(tag).resolvedOptions();
  console.log(tag, caseFirst, ignorePunctuation, ["a", "A", "a-b", "ab", "å", "z"].sort(compare).join(" "));
}
