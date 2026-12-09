// Intl.DateTimeFormat#formatRange joins the endpoints with thin spaces around
// the en dash (U+2009 U+2013 U+2009), and a day period both endpoints share is
// written once, after the end time.
const H = 3600000;
const show = (o: Intl.DateTimeFormatOptions, end: number) => {
  const f = new Intl.DateTimeFormat("en-US", { timeZone: "UTC", ...o });
  const s = f.formatRange(new Date(0), new Date(end));
  const marks = [...s].filter((c) => c === " " || c.charCodeAt(0) > 127)
    .map((c) => "U+" + c.charCodeAt(0).toString(16).padStart(4, "0")).join(" ");
  const parts = f.formatRangeToParts(new Date(0), new Date(end))
    .map((p) => p.source + ":" + p.type + ":" + p.value).join("|");
  console.log(JSON.stringify(o), JSON.stringify(s), marks);
  console.log("  " + JSON.stringify(parts));
};

show({}, 24 * H);
show({ dateStyle: "medium" }, 24 * H);
show({ timeStyle: "short" }, H);
show({ timeStyle: "short" }, H / 2);
show({ timeStyle: "short" }, 13 * H);
show({ timeStyle: "medium" }, H);
show({ hour: "numeric" }, H);
const dt: Intl.DateTimeFormatOptions = {
  year: "numeric", month: "numeric", day: "numeric", hour: "numeric", minute: "numeric",
};
show(dt, H);
show(dt, H / 2);
show(dt, 13 * H);
show(dt, 25 * H);
show({ weekday: "short", hour: "numeric" }, H);
