// formatRange across calendars, a missing differing year, the date-time glue
// and the single formats a range inherits.
const at = (y: number, m: number, d: number, h = 0) => new Date(Date.UTC(y, m - 1, d, h));
const start = at(1970, 1, 1);
const cases: [string, Intl.DateTimeFormatOptions, Date, Date][] = [
  ["th", { month: "short", day: "numeric" }, start, at(1970, 1, 2)],
  ["th", { dateStyle: "medium" }, start, at(1970, 1, 2)],
  ["th", { dateStyle: "long" }, start, at(1970, 2, 3)],
  ["ja-JP-u-ca-japanese", { dateStyle: "medium" }, start, at(1970, 1, 2)],
  ["ja-JP-u-ca-japanese", { dateStyle: "long" }, start, at(1970, 2, 3)],
  ["zh-TW-u-ca-roc", { dateStyle: "medium" }, start, at(1970, 1, 2)],
  ["zh-TW-u-ca-roc", { dateStyle: "long" }, start, at(1970, 2, 3)],
  ["hi-u-ca-indian", { dateStyle: "medium" }, start, at(1970, 1, 2)],
  ["en-u-ca-persian", { dateStyle: "medium" }, start, at(1970, 1, 2)],
  ["en-u-ca-buddhist", { dateStyle: "medium" }, start, at(1970, 1, 2)],
  ["fa", {}, start, at(1970, 1, 2)],
  ["fa", { dateStyle: "medium" }, start, at(1970, 1, 2)],
  ["en-US", { month: "numeric", day: "numeric" }, start, at(1971, 1, 1)],
  ["en-US", { month: "short", day: "numeric" }, start, at(1971, 1, 1)],
  ["de", { month: "long", day: "numeric" }, start, at(1971, 1, 1)],
  ["en-US", { month: "numeric", day: "numeric" }, start, at(1970, 1, 1, 5)],
  ["zh-TW", { dateStyle: "medium", timeStyle: "short" }, start, at(1970, 1, 1, 1)],
  ["az", { dateStyle: "medium", timeStyle: "short" }, start, at(1970, 1, 1, 1)],
  ["ko", { dateStyle: "medium", timeStyle: "short" }, start, at(1970, 1, 1, 1)],
  ["de", { dateStyle: "medium", timeStyle: "short" }, start, at(1970, 1, 1, 1)],
  ["en-NZ", { dateStyle: "medium" }, start, at(1970, 1, 2)],
  ["en-NZ", { dateStyle: "medium" }, start, start],
];
for (const [locale, options, a, b] of cases) {
  const f = new Intl.DateTimeFormat(locale, { ...options, timeZone: "UTC" });
  const parts = f.formatRangeToParts(a, b).map((p) => `${p.source[0]}:${p.value}`).join("|");
  console.log(locale, JSON.stringify(options), JSON.stringify(f.format(a)), JSON.stringify(f.formatRange(a, b)), JSON.stringify(parts));
}
for (const locale of ["th", "fa", "ja-JP-u-ca-japanese", "en-US"]) {
  console.log(locale, new Intl.DateTimeFormat(locale).resolvedOptions().calendar);
}
