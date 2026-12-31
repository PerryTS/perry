// A write to process.env.TZ acts at once and not before it runs. A formatter
// keeps the zone that it was built with.
const date = new Date(Date.UTC(2026, 0, 5, 12));
const start = Intl.DateTimeFormat().resolvedOptions().timeZone;
console.log("before the first write", start !== "Asia/Tokyo");
const show = (name: string) =>
  console.log(
    name, date.getHours(), date.getTimezoneOffset(), date.toLocaleTimeString("en-US"),
    new Intl.DateTimeFormat("en-US", { dateStyle: "short", timeStyle: "short" }).format(date),
    Intl.DateTimeFormat().resolvedOptions().timeZone,
  );
process.env.TZ = "Asia/Tokyo";
show("named");
const kept = new Intl.DateTimeFormat("en-US", { timeStyle: "short" });
process.env.TZ = "America/New_York";
show("again");
console.log("kept", kept.format(date), kept.resolvedOptions().timeZone);
process.env["TZ"] = "UTC";
show("bracket");
const key = "T" + "Z";
process.env[key] = "Europe/Paris";
show("computed");
Object.assign(process.env, { TZ: "Asia/Tokyo" });
show("assign");
