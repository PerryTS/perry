// A time with only a minute or a second has no hour and no day period, in the
// separator of the locale.
const date = new Date(Date.UTC(2026, 2, 5, 18, 7, 3));
const later = new Date(Date.UTC(2026, 2, 5, 18, 9, 5));
const N = "numeric" as const;
const T = "2-digit" as const;
const forms: Intl.DateTimeFormatOptions[] = [
  { minute: N }, { minute: T }, { second: N }, { second: T },
  { minute: N, second: N }, { minute: T, second: T }, { minute: N, second: T, hour12: true },
  { minute: N, second: N, timeZoneName: "short" },
  { day: N, minute: N, second: N }, { month: T, day: T, minute: T }, { year: N, month: N, day: N, second: N },
];
for (const locale of ["en-US", "en-GB", "de", "da", "fi", "bg", "ja", "ko", "zh-TW", "ar-EG", "bn", "ee"]) {
  for (const form of forms) {
    const options = { timeZone: "UTC", ...form };
    const format = new Intl.DateTimeFormat(locale, options);
    const types = format.formatToParts(date).map((part) => part.type).join();
    console.log(locale, JSON.stringify(form), format.format(date), types, format.formatRange(date, later));
    if (!form.timeZoneName) console.log(date.toLocaleString(locale, options), date.toLocaleTimeString(locale, options));
  }
}
