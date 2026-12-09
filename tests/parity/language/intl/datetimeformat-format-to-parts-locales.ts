// Intl.DateTimeFormat#formatToParts returns the locale's parts, and they join
// to what format returns.
const locales = ["en-US", "en-GB", "de", "ja", "zh-TW", "fr", "ko", "ar", "es"];
const opts: Intl.DateTimeFormatOptions[] = [
  {}, { dateStyle: "short" }, { dateStyle: "medium" }, { dateStyle: "long" },
  { timeStyle: "short" }, { timeStyle: "medium" }, { dateStyle: "medium", timeStyle: "short" },
  { month: "long", day: "numeric" }, { weekday: "short" },
  { hour: "numeric", minute: "2-digit" }, { hour: "numeric", minute: "2-digit", second: "2-digit" },
  { hour: "numeric", minute: "numeric", hourCycle: "h23" },
];
const d = new Date(Date.UTC(2026, 0, 5, 14, 7, 3));
for (const l of locales) {
  for (const o of opts) {
    const f = new Intl.DateTimeFormat(l, { timeZone: "UTC", ...o });
    const parts = f.formatToParts(d);
    const joined = parts.map((p) => p.value).join("");
    console.log(l, JSON.stringify(o), parts.map((p) => p.type + ":" + p.value).join("|"), joined === f.format(d));
  }
}
for (const l of ["en-US", "en-GB", "de", "ja"]) {
  const f = new Intl.DateTimeFormat(l, { timeZone: "UTC", hour: "numeric" });
  console.log(l, JSON.stringify(f.formatToParts(d)));
}
