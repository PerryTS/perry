// A Temporal value writes only the fields that it has, in the pattern of the
// language, and refuses options that name none of them.
const n = "numeric", t = "2-digit";
const values: [string, any][] = [
  ["PlainDate", new Temporal.PlainDate(2026, 3, 5)],
  ["PlainTime", new Temporal.PlainTime(0, 5, 9, 123)],
  ["PlainDateTime", new Temporal.PlainDateTime(2026, 3, 5, 14, 5, 9, 123)],
  ["PlainYearMonth", new Temporal.PlainYearMonth(2026, 3, "gregory")],
  ["PlainMonthDay", new Temporal.PlainMonthDay(3, 5, "gregory")],
];
const instant = Temporal.Instant.from("2026-07-05T05:05:09.123Z");
const zones = ["UTC", "+02:00", "-05:30"];
const options: any[] = [
  {}, { month: "long" }, { year: n, month: "long" }, { weekday: "long", year: n, month: "long", day: n },
  { hour: n, minute: t }, { hour12: true }, { dateStyle: "long" }, { timeStyle: "short" },
  { year: n, month: n, day: n, hour: n, minute: t }, { month: "long", hour: n },
  { era: "short", year: n, month: "long", day: n }, { era: "short" }, { weekday: "long" }, { second: n, fractionalSecondDigits: 2 },
];
const attempt = (run: () => string) => {
  try {
    return run();
  } catch (error: any) {
    return error.name;
  }
};
for (const locale of ["en-US", "en-GB", "de", "fr", "es", "pt-BR", "ru", "ja", "ko", "zh-CN", "ar-EG", "cs"]) {
  for (const option of options) {
    for (const [name, value] of values) {
      const own = { ...option, calendar: "gregory" };
      const format = new Intl.DateTimeFormat(locale, { ...own, timeZone: "UTC" });
      console.log(
        locale, JSON.stringify(option), name,
        attempt(() => format.format(value)), "|",
        attempt(() => format.formatToParts(value).map((p) => p.value).join("")), "|",
        attempt(() => value.toLocaleString(locale, own)),
      );
    }
  }
}
// A point in time is written in a zone: an Instant in the one of the options,
// a ZonedDateTime in its own, which it names when no field is asked for.
for (const locale of ["en-US", "en-GB", "de", "es", "ja", "pt-BR", "it"]) {
  for (const option of [...options, { timeZoneName: "short" }, { hour: n, timeZoneName: "shortOffset" }]) {
    for (const timeZone of zones) {
      const format = new Intl.DateTimeFormat(locale, { ...option, timeZone });
      console.log(
        locale, JSON.stringify(option), timeZone,
        attempt(() => instant.toLocaleString(locale, { ...option, timeZone })), "|",
        attempt(() => format.format(instant)), "|",
        attempt(() => format.formatToParts(instant).map((p) => p.value).join("")), "|",
        attempt(() => instant.toZonedDateTimeISO(timeZone).toLocaleString(locale, option)),
      );
    }
  }
}
