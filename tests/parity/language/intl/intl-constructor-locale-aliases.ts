// Every Intl constructor canonicalizes its locales with the CLDR alias data
// (UTS #35), even in a program that never names Intl.Locale or
// Intl.getCanonicalLocales: language, region, script, variant and -u- value
// aliases, and a RangeError for grandfathered tags.

function attempt(f: () => string): string {
  try {
    return f();
  } catch (e) {
    return (e as Error).name;
  }
}

const languages = new Intl.DisplayNames("en", { type: "language" });

const tags = [
  "iw",
  "in",
  "mo",
  "tl",
  "sh",
  "cmn-Hans-CN",
  "zh-guoyu",
  "ru-SU",
  "de-DD",
  "sv-aaland",
];
for (const tag of tags) {
  console.log(
    tag,
    attempt(() => new Intl.NumberFormat(tag).resolvedOptions().locale),
    attempt(() => new Intl.DateTimeFormat(tag).resolvedOptions().locale),
  );
}
console.log(new Intl.DateTimeFormat("en-u-ca-islamicc").resolvedOptions().locale);

// DisplayNames.of with type "language" canonicalizes the code it names.
for (const code of [
  "iw",
  "sh",
  "hy-arevmda",
  "art-lojban",
  "ru-SU",
  "sr-Qaai",
  "ja-Latn-hepburn-heploc",
]) {
  console.log(code, attempt(() => String(languages.of(code))));
}

// Number.prototype.toLocaleString resolves the aliased locale's symbols.
console.log((1234.5).toLocaleString("in"), (1234.5).toLocaleString("mo"));

// Grandfathered tags are not unicode_locale_id: RangeError everywhere.
for (const tag of ["zh-min-nan", "i-klingon"]) {
  console.log(
    tag,
    attempt(() => new Intl.NumberFormat(tag).format(1)),
    attempt(() => new Intl.DateTimeFormat(tag).format(0)),
    attempt(() => new Intl.Collator(tag).compare("a", "b").toString()),
    attempt(() => new Intl.PluralRules(tag).select(1)),
    attempt(() => (1).toLocaleString(tag)),
    attempt(() => String(languages.of(tag))),
  );
}
