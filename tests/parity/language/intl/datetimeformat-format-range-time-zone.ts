// Intl.DateTimeFormat writes the timeZoneName option after a space when the
// pattern shows a time, and formatRange writes a time zone name both endpoints
// share once, after the end time, unless the pattern shows seconds.
const H = 3600000;
const show = (o: Intl.DateTimeFormatOptions, end: number) => {
  const f = new Intl.DateTimeFormat("en-US", { timeZone: "UTC", ...o });
  const parts = f.formatRangeToParts(new Date(0), new Date(end))
    .map((p) => p.source + ":" + p.type + ":" + p.value).join("|");
  console.log(JSON.stringify(o), JSON.stringify(f.formatRange(new Date(0), new Date(end))));
  console.log("  " + JSON.stringify(parts));
};

const tz: Intl.DateTimeFormatOptions = { hour: "numeric", minute: "numeric", timeZoneName: "short" };
show(tz, H);
show(tz, H / 2);
show(tz, 13 * H);
show({ hour: "numeric", timeZoneName: "short" }, H);
show({ year: "numeric", month: "numeric", day: "numeric", ...tz }, H);
show({ year: "numeric", month: "numeric", day: "numeric", ...tz }, 25 * H);
for (const o of [
  { timeZoneName: "short" },
  { ...tz, second: "numeric" },
  { year: "numeric", month: "numeric", day: "numeric", ...tz },
] as Intl.DateTimeFormatOptions[]) {
  const f = new Intl.DateTimeFormat("en-US", { timeZone: "UTC", ...o });
  console.log(JSON.stringify(f.format(new Date(0))), f.formatToParts(new Date(0)).map((p) => p.type + ":" + p.value).join("|"));
}
show({ ...tz, second: "numeric" }, H);
