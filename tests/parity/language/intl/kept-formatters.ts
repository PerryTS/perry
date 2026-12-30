// A formatter that is kept writes what a new one writes: options are read once
// for each call, instances do not share, and the time zone is read each time.
let reads: string[] = [];
const options = (currency: string) => ({
  get style() { reads.push("style"); return "currency" as const; },
  get currency() { reads.push("currency"); return currency; },
});
console.log((1.5).toLocaleString("en-US", options("USD")), (1.5).toLocaleString("en-US", options("EUR")), reads.join());
reads = [];
const usd = new Intl.NumberFormat("en-US", options("USD"));
console.log(usd.format(1234.5), usd.format(-2), usd.formatToParts(-2).map((p) => p.type).join(), reads.join());
console.log(usd.resolvedOptions().currency, usd.resolvedOptions().style);
// A valueOf that builds and uses other formatters during the call.
const nested = { valueOf() { return Number(new Intl.NumberFormat("en-US", { maximumFractionDigits: 1 }).format(7.25)); } };
console.log(usd.format(nested as any), new Intl.NumberFormat("de").format(nested as any));

// More formatters than are kept at a time.
const digits: Intl.NumberFormat[] = [];
for (let i = 0; i < 200; i++) digits.push(new Intl.NumberFormat("en-US", { minimumFractionDigits: i % 7 }));
let wrong = 0;
for (let round = 0; round < 3; round++) {
  digits.forEach((f, i) => { if (f.format(1) !== (1).toFixed(i % 7)) wrong++; });
}
console.log("wrong", wrong);

const tags = ["en-US", "de-DE", "es", "fr-FR", "sv", "pt-PT", "en-IN", "de-CH", "ja", "he", "nb", "pl", "it", "tr", "ru", "uk", "ko", "cs", "da"];
const at = new Date(Date.UTC(2024, 6, 2, 15, 4, 5));
for (let round = 0; round < 2; round++) {
  for (const tag of tags) {
    console.log(tag, (1234567.891).toLocaleString(tag), 12345678901234567890n.toLocaleString(tag),
      at.toLocaleDateString(tag), at.toLocaleTimeString(tag), at.toLocaleString(tag), "ä".localeCompare("z", tag));
  }
}
for (const bad of ["not_a_tag", "x"]) {
  for (let i = 0; i < 2; i++) {
    for (const call of [() => (1).toLocaleString(bad), () => at.toLocaleDateString(bad), () => "a".localeCompare("b", bad)]) {
      try { console.log(call()); } catch (error) { console.log((error as Error).name); }
    }
  }
}

const styles: Intl.DateTimeFormatOptions[] = [
  { dateStyle: "medium", timeStyle: "short" }, { dateStyle: "short" }, { timeStyle: "medium" }, { dateStyle: "full" },
  { year: "numeric", month: "long", day: "numeric" }, { hour: "2-digit", minute: "2-digit", hour12: false },
];
for (const tag of ["en-US", "de-DE", "ja", "es"]) {
  for (const style of styles) {
    for (const timeZone of ["UTC", "Europe/Madrid", "America/New_York"]) {
      const f = new Intl.DateTimeFormat(tag, { ...style, timeZone });
      console.log(tag, f.format(at), f.format(57600000), f.formatToParts(at).map((p) => p.type[0]).join(""), f.resolvedOptions().timeZone);
    }
  }
}

// The host zone is read again: a formatter keeps the one it was built with.
const zones = ["Asia/Tokyo", "America/New_York"];
for (const zone of zones) {
  process.env.TZ = zone;
  const f = new Intl.DateTimeFormat("en-US", { timeStyle: "short" });
  console.log(zone, f.format(at), at.toLocaleString("en-US"), at.toLocaleTimeString("de-DE"));
}
