// Regional decimal symbols, sign glyphs and default numbering systems come
// from the locale's CLDR record, not its language's.
const tags = [
  "de", "de-CH", "de-LI", "de-AT", "fr-CH", "it-CH", "en-CH", "rm-CH",
  "en-IN", "es-MX", "pt-PT", "fr-CA", "ar-EG", "hi-IN", "bn-BD", "fi", "he",
];
for (const tag of tags) {
  const nf = new Intl.NumberFormat(tag);
  console.log(
    tag,
    nf.resolvedOptions().numberingSystem,
    JSON.stringify(nf.format(1234567.891)),
    JSON.stringify(nf.formatToParts(-1234.5)),
    JSON.stringify((1234.5).toLocaleString(tag)),
  );
}
console.log(JSON.stringify(new Intl.NumberFormat("fi", { signDisplay: "always" }).format(-0)));
console.log(JSON.stringify(new Intl.NumberFormat("ar", { signDisplay: "always" }).format(5)));
