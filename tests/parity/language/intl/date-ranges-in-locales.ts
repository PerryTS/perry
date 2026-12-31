// A range over one day, one month or more writes the interval pattern of the
// language, and its parts join to the same text.
const n = "numeric", t = "2-digit";
const start = Date.UTC(2026, 4, 17, 14, 30);
const ends = [0, 3600e3, 2 * 86400e3, 40 * 86400e3, 400 * 86400e3].map((step) => start + step);
const options: Intl.DateTimeFormatOptions[] = [
  {}, { month: "long" }, { year: n, month: "long" }, { month: "short", day: n },
  { year: n, month: "long", day: n }, { hour: n, minute: t }, { dateStyle: "medium" },
  { dateStyle: "long" }, { year: n, month: "narrow" },
  { month: "short", hour: n, minute: t }, { year: n, month: "long", day: n, hour: n, minute: t },
  { year: n, hour: n }, { day: n, hour: n },
];
for (const locale of ["en-US", "de", "fr", "es", "it", "pt-BR", "pl", "tr", "nl", "en-GB", "sv", "fi"]) {
  for (const option of options) {
    const format = new Intl.DateTimeFormat(locale, { ...option, timeZone: "UTC" });
    for (const end of ends) {
      const text = format.formatRange(start, end);
      const joined = format.formatRangeToParts(start, end).map((p) => p.value).join("");
      console.log(locale, JSON.stringify(option), text, joined === text);
    }
  }
}
