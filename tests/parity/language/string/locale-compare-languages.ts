// The order of letters in each language: localeCompare and Intl.Collator.
const words = [
  "zoe", "álvaro", "ana", "ñu", "nube", "eric", "élan", "Ana", "chico", "czar", "ci", "llama", "luz",
  "ø", "o", "ö", "oe", "ä", "ae", "az", "å", "y", "i", "ž", "z", "š", "s", "ß", "ss", "x-y", "xy", "x y",
  "10", "2", "x09", "x9", "Б", "ё", "е", "あ", "ア", "ｱ", "い", "一", "丁",
];
const tags: (string | undefined)[] = [
  undefined, "en", "es", "es-u-co-trad", "sv", "da", "de", "de-u-co-phonebk", "lt", "ja", "zh", "xx",
];
for (const tag of tags) {
  console.log(tag, words.slice().sort((a, b) => a.localeCompare(b, tag)).join(" "));
  const { locale, collation, caseFirst } = new Intl.Collator(tag).resolvedOptions();
  console.log("  ", locale, collation, caseFirst);
}
console.log(words.slice().sort((a, b) => a.localeCompare(b)).join(" "));
console.log(words.slice().sort(new Intl.Collator("es").compare).join(" "));

const mixed = ["a", "A", "á", "Á", "ab", "a b", "a-b", "2", "10", "02", "é", "e\u0301"];
function show(name: string, options: Intl.CollatorOptions, tag = "en") {
  const { compare } = new Intl.Collator(tag, options);
  const sorted = mixed.slice().sort(compare);
  let text = sorted[0];
  for (let i = 1; i < sorted.length; i++) text += (compare(sorted[i - 1], sorted[i]) ? " < " : " = ") + sorted[i];
  console.log(name, tag, text);
}
for (const sensitivity of ["base", "accent", "case", "variant"] as const) show(sensitivity, { sensitivity });
for (const caseFirst of ["upper", "lower", "false"] as const) {
  show(caseFirst, { caseFirst });
  show(caseFirst, { caseFirst }, "da");
}
show("numeric", { numeric: true });
show("numeric", {}, "en-u-kn");
show("ignorePunctuation", { ignorePunctuation: true });
show("search", { usage: "search" }, "de");
show("phonebook", { collation: "phonebk" } as Intl.CollatorOptions, "de");
// The two forms of one letter are equal, in every language that orders it apart.
for (const tag of ["en", "es", "sv", "lt"]) {
  console.log(tag, "ñ".localeCompare("n\u0303", tag), "å".localeCompare("a\u030a", tag), "é".localeCompare("e", tag));
}
// Options are read once for each call.
let reads = 0;
const options = { get numeric() { reads++; return true; } };
console.log("2".localeCompare("10", "en", options), "2".localeCompare("10", "en", options), reads);
