// Intl.getCanonicalLocales, Intl.Locale and supportedLocalesOf apply every
// kind of CLDR alias (UTS #35 CanonicalizeUnicodeLocaleId).

function attempt(f: () => string): string {
  try {
    return f();
  } catch (e) {
    return (e as Error).name;
  }
}

const tags = [
  // language
  "iw",
  "in",
  "sh",
  "mo",
  "tl",
  "cmn-Hans-CN",
  "hy-arevmda",
  "art-lojban",
  "zh-guoyu",
  // region, including the multi-replacement SU picked by likely subtags
  "en-SU",
  "hy-SU",
  "de-DD",
  "und-830",
  // script
  "sr-Qaai",
  // variant
  "ja-Latn-hepburn-heploc",
  "sv-aaland",
  // -u- extension values
  "en-u-ca-islamicc",
  "de-u-ks-primary",
  "en-u-ms-imperial",
  "und-u-rg-no23",
  // grandfathered tags are not unicode_locale_id
  "zh-min-nan",
  "i-klingon",
];
for (const tag of tags) {
  console.log(
    tag,
    attempt(() => Intl.getCanonicalLocales(tag).join()),
    attempt(() => new Intl.Locale(tag).toString()),
    attempt(() => Intl.DateTimeFormat.supportedLocalesOf([tag, "en"]).join()),
  );
}
