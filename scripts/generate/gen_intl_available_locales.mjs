#!/usr/bin/env node
// Generate crates/perry-runtime/src/intl/available_locales.txt: the locales each Intl
// service of the oracle's ICU build has data for, which ResolveLocale matches against.
//
// No CLDR file states ICU's per-service available locales (each ICU tree has its own), so
// they are read from the engine: a candidate is available to a service when constructing
// it resolves to the candidate itself. Candidates are every 2- and 3-letter language plus
// the locales, scripts and regions of the vendored CLDR tables.
//
// Usage: node scripts/generate/gen_intl_available_locales.mjs   (under the pinned oracle, .node-version)
//
// Output: one fixed-width record per locale, sorted by tag so the runtime can binary
// search it: the tag padded to 11 bytes, a space, the services padded to 6 bytes, a
// newline. Each service letter names the services sharing a set: n NumberFormat and
// DurationFormat, d DateTimeFormat, RelativeTimeFormat and DisplayNames, s Segmenter,
// l ListFormat, c Collator, p PluralRules.
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.join(path.dirname(fileURLToPath(import.meta.url)), "../..");
const cldr = path.join(root, "crates/perry-intl-data/cldr");
const out = path.join(root, "crates/perry-runtime/src/intl/available_locales.txt");

const tables = ["numbers.txt", "display_names.txt", "units.txt", "date_fields.txt"];
const locales = new Set();
const regions = new Set();
for (const table of tables) {
  for (const line of fs.readFileSync(path.join(cldr, table), "utf8").split("\n")) {
    const [locale, key] = line.split("\t");
    if (!locale) continue;
    locales.add(locale);
    for (const subtag of locale.split("-").slice(1)) {
      if (/^([A-Z]{2}|[0-9]{3})$/.test(subtag)) regions.add(subtag);
    }
    const region = table === "display_names.txt" && key?.startsWith("region/") && key.split("/").pop();
    if (region && /^([A-Z]{2}|[0-9]{3})$/.test(region)) regions.add(region);
  }
}

const services = {
  n: [(t) => new Intl.NumberFormat(t), (t) => new Intl.DurationFormat(t)],
  d: [
    (t) => new Intl.DateTimeFormat(t),
    (t) => new Intl.RelativeTimeFormat(t),
    (t) => new Intl.DisplayNames(t, { type: "region" }),
  ],
  s: [(t) => new Intl.Segmenter(t)],
  l: [(t) => new Intl.ListFormat(t)],
  c: [(t) => new Intl.Collator(t)],
  p: [(t) => new Intl.PluralRules(t)],
};
const available = new Map();

function probe(tag) {
  let canonical;
  try {
    [canonical] = Intl.getCanonicalLocales(tag);
  } catch {
    return false;
  }
  if (canonical !== tag) return false;
  let flags = "";
  for (const [letter, ctors] of Object.entries(services)) {
    const resolved = ctors.map((ctor) => ctor(tag).resolvedOptions().locale);
    if (resolved.some((locale) => locale !== resolved[0])) {
      throw new Error(`services of '${letter}' disagree on ${tag}: ${resolved}`);
    }
    if (resolved[0] === tag) flags += letter;
  }
  if (flags) available.set(tag, flags);
  return flags !== "";
}

const scripts = new Map();
const languages = new Set();
for (const locale of locales) {
  const [language, script] = locale.split("-");
  languages.add(language);
  if (script?.length === 4) {
    if (!scripts.has(language)) scripts.set(language, new Set());
    scripts.get(language).add(script);
  }
}
const letters = "abcdefghijklmnopqrstuvwxyz";
for (const a of letters) {
  for (const b of letters) {
    languages.add(a + b);
    for (const c of letters) languages.add(a + b + c);
  }
}
const commonScripts = ["Latn", "Cyrl", "Arab", "Hans", "Hant", "Deva"];
for (const language of languages) {
  if (language === "root" || !probe(language)) continue;
  for (const region of regions) probe(`${language}-${region}`);
  for (const script of new Set([...(scripts.get(language) ?? []), ...commonScripts])) {
    probe(`${language}-${script}`);
    for (const region of regions) probe(`${language}-${script}-${region}`);
  }
}

const TAG_WIDTH = 11;
const SERVICES_WIDTH = 6;
const records = [...available]
  .sort(([a], [b]) => (a < b ? -1 : 1))
  .map(([tag, flags]) => {
    if (tag.length > TAG_WIDTH) throw new Error(`${tag} is wider than ${TAG_WIDTH} bytes`);
    return `${tag.padEnd(TAG_WIDTH)} ${flags.padEnd(SERVICES_WIDTH)}\n`;
  });
fs.writeFileSync(out, records.join(""));
console.log(out, available.size, "locales");
