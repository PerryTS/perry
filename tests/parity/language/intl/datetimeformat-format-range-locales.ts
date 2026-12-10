// Intl.DateTimeFormat#formatRange lays out each locale's CLDR interval
// pattern for the greatest differing field, and formatRangeToParts tags the
// parts of each half startRange/endRange and the rest shared.
const H = 3600000;
const D = 24 * H;
const show = (locale: string, o: Intl.DateTimeFormatOptions, end: number) => {
  const f = new Intl.DateTimeFormat(locale, { timeZone: "UTC", ...o });
  const parts = f.formatRangeToParts(0, end)
    .map((p) => p.source[0] + ":" + p.type + ":" + p.value).join("|");
  console.log(locale, JSON.stringify(o), end, JSON.stringify(f.formatRange(0, end)));
  console.log("  " + JSON.stringify(parts));
};

const english = ["en-US", "en-GB", "en-CA", "en-AU", "en-IE", "en-IN", "en-NZ", "en-ZA", "en-SG", "en-150"];
for (const locale of english) {
  show(locale, {}, D);
  // Perry's single en-NZ medium date is ICU4X's `1/01/1970`, ICU4C's `1 Jan 1970`.
  if (locale !== "en-NZ") show(locale, { dateStyle: "medium" }, D);
  show(locale, { hour: "numeric", minute: "numeric" }, H);
  show(locale, { hour: "numeric" }, H);
}

for (const locale of ["de", "fr", "es", "it", "nl", "pt-BR", "ru", "pl", "tr", "ja", "zh-CN", "zh-TW", "ko", "hi"]) {
  show(locale, {}, D);
  show(locale, { dateStyle: "medium" }, D);
  show(locale, { dateStyle: "long" }, 40 * D);
  show(locale, { hour: "numeric", minute: "numeric" }, H);
}

show("en-US", { dateStyle: "full" }, D);
show("en-US", { dateStyle: "medium" }, 400 * D);
show("en-US", { month: "long" }, 40 * D);
show("en-US", { year: "numeric", month: "short" }, 40 * D);
show("en-US", { year: "2-digit", month: "2-digit", day: "2-digit" }, D);
show("en-US", { year: "numeric", era: "short" }, 400 * D);
show("en-US", { hour: "numeric", minute: "numeric", hourCycle: "h23" }, H);
show("en-US", { hour: "numeric", minute: "numeric", second: "numeric" }, H);
show("en-US", { hour: "numeric", minute: "numeric" }, D + H);
show("en-US", { dateStyle: "long", timeStyle: "short" }, H);
show("en-US", { dateStyle: "medium", timeStyle: "medium" }, H);
show("en-US", { dateStyle: "medium", timeStyle: "short" }, D);
show("en-GB", { dateStyle: "full" }, D);
show("de", { dateStyle: "full" }, D);
show("de", { dateStyle: "long", timeStyle: "short" }, H);
show("de", { hour: "numeric", minute: "numeric" }, D + H);
show("ja", { hour: "numeric", minute: "numeric", hour12: true }, H);
show("ko", { dateStyle: "medium", timeStyle: "short" }, H);
show("en-US", { hour: "numeric", minute: "numeric", hourCycle: "h11" }, H);
show("en-US", { hour: "numeric", minute: "numeric", hourCycle: "h24" }, H);
show("ja", { hour: "numeric", minute: "numeric", hourCycle: "h12" }, H);
show("de", { hour: "numeric", minute: "numeric", hourCycle: "h12" }, H);
show("de", { hour: "numeric", minute: "numeric", hourCycle: "h11" }, H);
show("ko", { hour: "numeric", minute: "numeric", hourCycle: "h23" }, H);
show("en-US", { hour: "numeric", minute: "numeric", timeZone: "Asia/Kolkata" }, H);
show("en-US", { dateStyle: "medium", timeStyle: "short", timeZone: "America/New_York" }, 6 * H);
