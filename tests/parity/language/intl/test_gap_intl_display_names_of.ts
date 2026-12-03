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

for (const [type, code] of [
  ["region", "1"],
  ["script", "abc"],
  ["language", "x!"],
  ["currency", "ab"],
  ["calendar", "gregorian"],
  ["dateTimeField", "foo"],
]) {
  try {
    new Intl.DisplayNames(["en"], { type: type as Intl.DisplayNamesType }).of(code);
    console.log(type, "no throw");
  } catch (e) {
    console.log(type, (e as Error).name, (e as Error).message);
  }
}
