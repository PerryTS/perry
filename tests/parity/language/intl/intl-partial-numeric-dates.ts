// A date of digits with only some of its fields, or with fields of different
// widths, takes the locale's order, separators and widths, and an hour on the
// other clock takes the locale's width.
const date = new Date(Date.UTC(2026, 2, 5, 18, 7, 3));
const n = "numeric" as const;
const t = "2-digit" as const;
type Opt = Intl.DateTimeFormatOptions;
const dates: Opt[] = [
  { year: n, month: t },
  { year: n, month: n },
  { year: t, month: t },
  { month: n, day: n },
  { month: t, day: t },
  { month: n, day: t },
  { month: t, day: n },
  { year: n },
  { year: t },
  { month: n },
  { month: t },
  { day: n },
  { day: t },
  { year: n, month: t, day: n },
  { year: n, month: n, day: t },
  { year: t, month: t, day: t },
];
const times: Opt[] = [
  { month: n, day: n, hour: n, minute: t },
  { month: t, day: t, hour: t, minute: t, hour12: false },
  { hour: n, minute: n, second: n, hour12: false },
  { hour: n, minute: n, second: n, hour12: true },
  { hour: n, minute: t, hour12: false },
  { hour: n, hour12: false },
];
const locales = [
  "en-US", "en-CA", "en-GB", "en-AU", "sv-SE", "da-DK", "de-DE", "de-AT", "fr-FR", "fr-CA",
  "es-ES", "es-MX", "pt-BR", "it-IT", "nl-NL", "pl-PL", "hu-HU", "fi-FI", "ru-RU",
  "tr-TR", "ar-EG", "hi-IN", "ja-JP", "zh-TW", "zh-HK", "zh-CN", "vi-VN", "id-ID",
  "ko-KR", "en-ZA",
];
for (const locale of locales) {
  const show = (o: Opt) => new Intl.DateTimeFormat(locale, { ...o, timeZone: "Asia/Taipei" }).format(date);
  console.log(locale, dates.map(show).join(" | "));
  console.log(locale, times.map(show).join(" | "));
}

for (const locale of ["zh-TW", "en-CA", "sv-SE", "de-DE"]) {
  const zone = { timeZone: "Asia/Taipei" };
  console.log(locale, date.toLocaleString(locale, { ...zone, hour12: false }));
  console.log(locale, date.toLocaleDateString(locale, { ...zone, year: n, month: t }));
  const parts = new Intl.DateTimeFormat(locale, { ...zone, month: n, day: n }).formatToParts(date);
  console.log(locale, JSON.stringify(parts));
}

// Midnight and noon on every clock: ja writes h12 as 12, h11 as 0.
const night = new Date(Date.UTC(2026, 11, 25, 0, 30, 9));
const noon = new Date(Date.UTC(2026, 11, 25, 12, 0, 0));
for (const locale of ["ja-JP", "ja-JP-u-hc-h12", "ko-KR", "en-US", "zh-TW"]) {
  for (const hourCycle of [undefined, "h11", "h12", "h23", "h24"] as const) {
    const show = (o: Opt) => {
      const format = new Intl.DateTimeFormat(locale, { ...o, hourCycle, timeZone: "UTC" });
      return `${format.format(night)} ${format.format(noon)}`;
    };
    const at = [{ hour: n, minute: t }, { hour: t, minute: t, second: t }, { year: n, month: n, day: n, hour: n, minute: t }] as Opt[];
    console.log(locale, hourCycle, at.map(show).join(" | "));
  }
}

// ko has one pattern for one-digit fields and one for two-digit fields.
for (const second of [n, t]) for (const minute of [n, t]) for (const hour of [n, t]) {
  console.log(hour, minute, second, noon.toLocaleTimeString("ko-KR", { hour, minute, second, hour12: false, timeZone: "UTC" }));
}

// The time styles are candidates too: es-AR writes `06:07:03` for `hms` but
// `06:07:03 p. m.` for two-digit fields, am-ET puts the day period first in `hm` only.
// A zone and a range over two days pick again (vi `0:30`, but `00:30 UTC`).
for (const locale of ["es-AR", "es-MX", "fr-CA", "am-ET", "vi-VN", "mk-MK", "gu-IN", "my-MM", "de-DE", "en-US"]) {
  const zone = { timeZone: "UTC" };
  const clocks: Opt[] = [{ hour: n, minute: n }, { hour: n, minute: t }, { hour: t, minute: t }, { hour: n, minute: n, second: n }, { hour: n, minute: t, second: t }, { hour: t, minute: t, second: t }];
  const show = (o: Opt) => date.toLocaleTimeString(locale, { ...zone, ...o });
  console.log(locale, date.toLocaleTimeString(locale, zone), clocks.map(show).join(" | "));
  console.log(locale, clocks.map((o) => show({ ...o, hour12: true })).join(" | "));
  // Perry writes the zone behind the time, my-MM puts it in front.
  if (locale !== "my-MM") console.log(locale, clocks.slice(0, 3).map((o) => new Intl.DateTimeFormat(locale, { ...zone, ...o, timeZoneName: "short" }).format(night)).join(" | "));
  console.log(locale, clocks.slice(0, 1).map((o) => new Intl.DateTimeFormat(locale, { ...zone, ...o, hourCycle: "h24" }).format(noon)).join(" | "));
  for (const o of [clocks[0], { year: n, month: n, day: n, ...clocks[0] }]) {
    // Perry joins the added date and the time of a fr-CA range with a comma, Node with a space.
    if (locale !== "fr-CA") console.log(locale, new Intl.DateTimeFormat(locale, { ...zone, ...o }).formatRange(date, night));
  }
}

// With seconds a zone leaves the time as it is (en-GB `0:30:09 UTC`), without
// them it picks another pattern (`00:30 UTC`, lt `00:30; UTC`). A range within
// one day joins the date and the time in its own way (pt `{1} {0}`).
const later = new Date(+date + 7.2e6);
for (const locale of ["en-GB", "de-DE", "lt-LT", "he-IL", "pt-BR", "da-DK", "fi-FI", "et-EE", "ar-EG"]) {
  const zone = { timeZone: "UTC" };
  const beside: Opt[] = [{ hour: n, minute: t }, { hour: n, minute: t, second: t }, { hour: t, minute: t, second: t }];
  console.log(locale, beside.map((o) => new Intl.DateTimeFormat(locale, { ...zone, ...o, timeZoneName: "short" }).format(night)).join(" | "));
  const day = new Intl.DateTimeFormat(locale, { ...zone, year: n, month: t, day: t, hour: t, minute: t });
  console.log(locale, day.format(date), "|", day.formatRange(date, later));
}

// How like a pattern's zone is to the one asked for counts too: an offset is as
// near to a generic zone as to a name (de `09:07:03 GMT+8`, but `9:07:03 MEZ`).
const morning = new Date(Date.UTC(2026, 2, 5, 9, 7, 3));
const seconds: Opt[] = [
  { hour: n, minute: n, second: n },
  { hour: n, minute: n, second: t },
  { hour: n, minute: t, second: n },
  { hour: n, minute: t, second: t },
];
for (const locale of ["en-GB", "de-DE", "it-IT", "ru-RU", "pt-PT", "pl-PL", "tr-TR", "es-ES", "yo"]) {
  for (const timeZoneName of ["short", "shortOffset", "longOffset"] as const) {
    // es writes an offset in brackets and yo names it WAT, which Perry does not.
    if (locale === "es-ES" || locale === "yo") continue;
    const show = (o: Opt) => new Intl.DateTimeFormat(locale, { ...o, timeZoneName, timeZone: "UTC" }).format(morning);
    console.log(locale, timeZoneName, seconds.map(show).join(" | "));
  }
  // A numeric hour beside one field of two digits, alone and beside a partial date.
  for (const day of [{}, { year: n, month: t }, { month: n, day: n }, { year: n, month: n, day: n }] as Opt[]) {
    const show = (o: Opt) => new Intl.DateTimeFormat(locale, { ...day, ...o, timeZone: "UTC" }).format(morning);
    console.log(locale, seconds.map(show).join(" | "));
  }
}

// The `numberingSystem` option decides the digits of a Date's own methods as well.
for (const [locale, numberingSystem] of [["ar-EG", "latn"], ["bn-BD", "latn"], ["mr-IN", "latn"], ["ne-NP", "latn"], ["my-MM", "latn"], ["de-DE", "arab"], ["ar-EG-u-nu-latn", "arab"], ["ar-EG", undefined]] as const) {
  const o = { numberingSystem, timeZone: "UTC" };
  console.log(locale, numberingSystem, morning.toLocaleDateString(locale, { ...o, day: t }), morning.toLocaleString(locale, { ...o, day: t }), morning.toLocaleDateString(locale, { ...o, month: t, day: t }));
  console.log(locale, numberingSystem, morning.toLocaleTimeString(locale, { ...o, hour: t, minute: t, hour12: false }), morning.toLocaleString(locale, { ...o, year: n, month: n, day: n }));
}

// A range looks the date and the time up again by the fields that were found:
// es-CL `03-2026` becomes `3/2026`, and with seconds one day loses its zeros.
for (const locale of ["es-CL", "es-PR", "en-ZA", "gu-IN", "kn-IN", "hy-AM", "de-DE"]) {
  const show = (o: Opt, end: number) => new Intl.DateTimeFormat(locale, { ...o, timeZone: "UTC" }).formatRange(morning, +morning + end);
  for (const day of [{ year: n, month: n }, { year: n, month: t }, { month: t, day: t }, { year: n, month: n, day: n }] as Opt[]) {
    const clock: Opt = { ...day, hour: n, minute: t, hour12: false };
    console.log(locale, show(clock, 1.08e7), "|", show(clock, 40 * 864e5), "|", show({ ...clock, second: t }, 1.08e7));
  }
}
console.log(new Intl.DateTimeFormat("zh-Hans-HK", { year: t, month: n, timeZone: "UTC" }).format(morning));
// A month alone keeps its zero, the full style's words stand beside an offset,
// and the times of a range whose zone changes take the pattern of a range too.
const clock: Opt = { hour: t, minute: t, second: t, timeZone: "UTC" };
for (const locale of ["de-DE", "es-CL", "ro-RO"]) {
  for (const alone of [{ month: t }, { month: n }, { day: t }, { year: t }] as Opt[]) {
    console.log(locale, new Intl.DateTimeFormat(locale, { ...clock, ...alone }).formatRange(morning, +morning + 1.08e7));
  }
}
for (const locale of ["ja-JP", "cs-CZ", "de-DE"]) {
  console.log(locale, new Intl.DateTimeFormat(locale, { ...clock, timeZoneName: "shortOffset" }).format(morning));
}
console.log(new Intl.DateTimeFormat("ja-JP", { ...clock, timeZoneName: "short" }).formatRange(morning, +morning + 1.08e7));
console.log(new Intl.DateTimeFormat("ro-RO", { ...clock, year: n, hour: n, timeZoneName: "longOffset", timeZone: "America/New_York" }).formatRange(morning, +morning + 40 * 864e5));
