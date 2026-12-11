// Intl.DateTimeFormat with locale time fields and timeZoneName: the zone name
// follows the locale's time layout and hour cycle, after the era when there is
// one, and a trailing literal (`00 Uhr`, `0時`) runs into the zone's literal.
const at = [new Date(0), new Date(Date.UTC(2026, 0, 5, 14, 7, 3))];
const tz = { timeZoneName: "short", timeZone: "UTC" } as const;
const hm = { hour: "numeric", minute: "numeric" } as const;
const ymd = { year: "numeric", month: "numeric", day: "numeric" } as const;
const cases: [string, Intl.DateTimeFormatOptions][] = [];
for (const locale of ["en-US", "de-DE", "ja-JP", "fr-FR", "en-GB"]) {
  cases.push([locale, { ...hm, ...tz }], [locale, { ...ymd, ...hm, ...tz }]);
}
for (const locale of ["en-US", "de-DE", "fr-FR", "en-GB"]) {
  cases.push([locale, { era: "short", ...ymd, ...hm, ...tz }]);
}
for (const locale of ["de-DE", "ja-JP"]) {
  cases.push([locale, { ...hm, hour12: true, ...tz }], [locale, { hour: "numeric", ...tz }]);
}
for (const [locale, options] of cases) {
  const f = new Intl.DateTimeFormat(locale, options);
  for (const d of at) {
    const parts = f.formatToParts(d).map((p) => p.type + "=" + p.value).join(";");
    console.log(locale, JSON.stringify(options), JSON.stringify(f.format(d)), parts);
  }
}
const range = new Intl.DateTimeFormat("en-US", { ...ymd, ...hm, ...tz });
console.log(JSON.stringify(range.formatRange(at[0], new Date(3600000))));
console.log(range.formatRangeToParts(at[0], new Date(46800000)).map((p) => p.source + ":" + p.type + "=" + p.value).join(";"));
