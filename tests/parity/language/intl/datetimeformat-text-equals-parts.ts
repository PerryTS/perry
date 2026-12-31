// format, formatToParts and the Date methods write one pattern, the one of the
// language: names, order, separators and the width of the hour.
const locales = [
  "en-US", "en-GB", "de", "de-CH", "fr", "es", "es-MX", "it", "pt-BR", "nl", "pl", "ru",
  "tr", "ja", "ko", "zh-CN", "ar-EG", "he", "hi", "sv", "fi", "cs", "hu", "vi",
];
const n = "numeric", t = "2-digit";
const options: Intl.DateTimeFormatOptions[] = [
  { month: "long" }, { month: "short" }, { month: "narrow" },
  { year: n, month: "long" }, { year: n, month: "short" }, { year: t, month: "long" },
  { year: n, month: n }, { month: "long", day: n }, { year: n, month: "short", day: t },
  { weekday: "long", month: "long", day: n }, { weekday: "short", year: n, month: n, day: n },
  { weekday: "long", hour: n }, { month: "long", day: n, hour: n, minute: t },
  { hour: n }, { hour: n, minute: t }, { hour: t, minute: t, second: t },
  { hour: n, minute: t, hour12: true }, { hour: n, minute: t, hourCycle: "h23" },
  { minute: t, second: t, fractionalSecondDigits: 2 },
  { year: n, month: n, day: n, hour: n, minute: t },
  { era: "short", year: n, month: "long" }, { hour: n, dayPeriod: "long" },
];
const dates = [new Date(Date.UTC(2026, 11, 1, 0, 5, 9, 123)), new Date(Date.UTC(2026, 4, 17, 14, 30, 45, 6))];
for (const locale of locales) {
  for (const option of options) {
    const format = new Intl.DateTimeFormat(locale, { ...option, timeZone: "UTC" });
    for (const date of dates) {
      const text = format.format(date);
      const parts = format.formatToParts(date);
      const same = parts.map((p) => p.value).join("") === text;
      console.log(locale, JSON.stringify(option), text, parts.map((p) => p.type).join(" "), same);
    }
  }
}
