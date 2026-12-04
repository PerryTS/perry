// Intl.DisplayNames.prototype.of returns the CLDR name for every type, with
// both fallbacks: "code" hands back the canonical code for a code without a
// name, "none" hands back undefined. A malformed code throws a RangeError.
const cases: Array<[string, string[]]> = [
  ["region", ["US", "DE", "419", "ZZ", "QO"]],
  ["script", ["Latn", "Cyrl", "Zzzz", "Qaaa"]],
  ["language", ["en", "en-GB", "zh-Hant-TW", "sr-Latn", "fr-CA", "xyz"]],
  ["currency", ["USD", "eur", "JPY", "XXX", "QQQ"]],
  ["calendar", ["gregory", "islamic-umalqura", "japanese", "abcdef"]],
  ["dateTimeField", ["era", "year", "weekOfYear", "dayPeriod", "timeZoneName"]],
];

for (const locale of ["en", "de"]) {
  for (const fallback of ["code", "none"] as const) {
    for (const [type, codes] of cases) {
      const dn = new Intl.DisplayNames([locale], { type: type as Intl.DisplayNamesType, fallback });
      console.log(locale, fallback, type, codes.map((code) => String(dn.of(code))).join(" | "));
    }
  }
}

const short = new Intl.DisplayNames(["en"], { type: "region", style: "short" });
console.log("short", short.of("GB"), short.of("HK"));
const standard = new Intl.DisplayNames(["en"], { type: "language", languageDisplay: "standard" });
console.log("standard", standard.of("en-GB"), standard.of("zh-Hant-TW"));

// V8 keeps the case of region, script and calendar codes, so only the
// canonical case finds a name. Currency matches any case but falls back to
// the code as written; language codes are canonicalized first.
const caseCodes: Array<[string, string[]]> = [
  ["region", ["us", "Us", "de", "zz", "qo"]],
  ["script", ["latn", "LATN", "zzzz"]],
  ["language", ["EN-GB", "zh-hant-tw", "sr-latn", "XYZ"]],
  ["currency", ["usd", "Eur", "qqq"]],
  ["calendar", ["GREGORY", "Gregory", "ETHIOAA", "ethiopic-amete-alem", "ISLAMIC"]],
];
for (const fallback of ["code", "none"] as const) {
  for (const [type, codes] of caseCodes) {
    const dn = new Intl.DisplayNames(["en"], { type: type as Intl.DisplayNamesType, fallback });
    console.log("case", fallback, type, codes.map((code) => String(dn.of(code))).join(" | "));
  }
}

// A single variant has a name; several are sorted and joined, which no name
// matches, so "code" prints them and "none" gives undefined.
const variants = ["en-GB-oxendict", "de-CH-1996", "sl-rozaj", "sl-rozaj-biske", "sl-IT-rozaj-biske-1994",
  "sr-Latn-RS-ekavsk", "en-US-posix", "en-abcde", "xyz-oxendict", "en-ZZ-oxendict", "en-alalc97"];
for (const locale of ["en", "de"]) {
  for (const languageDisplay of ["dialect", "standard"] as const) {
    for (const fallback of ["code", "none"] as const) {
      const dn = new Intl.DisplayNames([locale], { type: "language", languageDisplay, fallback });
      console.log("variant", locale, languageDisplay, fallback, variants.map((code) => String(dn.of(code))).join(" | "));
    }
  }
}

for (const [type, code] of [
  ["region", "1"],
  ["script", "abc"],
  ["language", "x!"],
  ["currency", "ab"],
  ["calendar", "gregorian"],
  ["calendar", "GREGORIAN"],
  ["dateTimeField", "foo"],
  ["dateTimeField", "ERA"],
]) {
  try {
    new Intl.DisplayNames(["en"], { type: type as Intl.DisplayNamesType }).of(code);
    console.log(type, "no throw");
  } catch (e) {
    console.log(type, (e as Error).name, (e as Error).message);
  }
}
