// ECMA-402 ResolveLocale: every Intl service matches the requested locales
// against the locales it has data for (dropping trailing subtags, falling back
// to the default locale) and keeps only its relevant -u- keywords.

function attempt(f: () => string): string {
  try {
    return f();
  } catch (e) {
    return (e as Error).name;
  }
}

type Service = (tags: string | string[]) => { resolvedOptions(): { locale: string } };
const services: [string, Service][] = [
  ["NumberFormat", (t) => new Intl.NumberFormat(t)],
  ["DateTimeFormat", (t) => new Intl.DateTimeFormat(t)],
  ["Collator", (t) => new Intl.Collator(t)],
  ["PluralRules", (t) => new Intl.PluralRules(t)],
  ["RelativeTimeFormat", (t) => new Intl.RelativeTimeFormat(t)],
  ["ListFormat", (t) => new Intl.ListFormat(t)],
  ["DisplayNames", (t) => new Intl.DisplayNames(t, { type: "region" })],
  ["Segmenter", (t) => new Intl.Segmenter(t)],
  ["DurationFormat", (t) => new (Intl as any).DurationFormat(t)],
];

const tags = [
  "ru-SU",
  "de-CH-1996",
  "en-ZZ",
  "zh-Hant-HK",
  "pt-AO",
  "sr-Latn-ME",
  "es-419",
  "hyw",
  "jbo",
  "agq",
  "lag",
  "en-u-ca-buddhist",
  "en-US-u-nu-thai",
  "en-u-nu-bogus",
  "de-u-co-phonebk-kn",
  "en-u-kf-upper",
  "en-u-hc-h23",
  "th-u-ca-gregory-nu-thai",
  "de-CH-u-co-phonebk-nu-arab",
  "en-t-ja-u-foo-nu-thai-x-a",
];
for (const [name, make] of services) {
  console.log(name);
  for (const tag of tags) {
    console.log(" ", tag, attempt(() => make(tag).resolvedOptions().locale));
  }
  console.log("  list", attempt(() => make(["xx", "hyw", "pt-AO"]).resolvedOptions().locale));
}

// supportedLocalesOf keeps the requested tags that have an available prefix.
const requested = ["yo", "jbo", "agq", "ru-RU", "de-CH-1996-u-nu-thai", "hyw", "xx"];
console.log("NumberFormat", Intl.NumberFormat.supportedLocalesOf(requested).join());
console.log("PluralRules", Intl.PluralRules.supportedLocalesOf(requested).join());
console.log("ListFormat", Intl.ListFormat.supportedLocalesOf(requested).join());
console.log("Collator", Intl.Collator.supportedLocalesOf(requested).join());

// Number.prototype.toLocaleString resolves like NumberFormat.
console.log((1234.5).toLocaleString("hyw"), (1234.5).toLocaleString("de-DE-1996-u-ca-buddhist"));

// ICU names no `und`: it substitutes the root locale's id.
const languages = new Intl.DisplayNames(["en"], { type: "language" });
const strict = new Intl.DisplayNames(["en"], { type: "language", fallback: "none" });
console.log(languages.of("und"), "|", languages.of("und-US"), "|", languages.of("und-Latn"));
console.log(strict.of("und"), strict.of("und-US"));
