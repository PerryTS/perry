#!/usr/bin/env python3
"""Generate crates/perry-intl-data/cldr/*.txt from CLDR JSON (cldr-json "full").

The tables cover the CLDR locale data ICU4X 2.3 does not ship as compiled data (or ships in a
shape that cannot reproduce ICU4C's output): number patterns (decimal, percent, currency,
accounting, compact), measurement-unit patterns, relative-time patterns, date-field and calendar
display names, date-time interval patterns, and the parent-locale rules that tie them
together.

Usage: python3 tools/gen_intl_cldr_data.py <cldr-json-dir> [<out-dir>]
  <cldr-json-dir> holds cldr-core/, cldr-numbers-full/, cldr-units-full/, cldr-dates-full/,
  cldr-localenames-full/ and cldr-cal-*-full/ from https://github.com/unicode-org/cldr-json/releases
  (48.2.3, the CLDR of Node 26's ICU 78.3).

Format: one sorted line per entry, `<locale>\\t<key>\\t<value>`. Values are fully resolved CLDR
values; an entry is omitted when the locale's parent (CLDR parentLocales, else truncation, root
last) resolves to the same value, so the runtime walks the parent chain until a key is found.
Lists inside a value are separated by U+001E, key/value pairs by U+001F.
"""
import json
import os
import sys

RS, US = "\x1e", "\x1f"
SRC = sys.argv[1]
OUT = sys.argv[2] if len(sys.argv) > 2 else os.path.join(
    os.path.dirname(__file__), "..", "cldr")

# ECMA-402 sanctioned simple units (IsSanctionedSingleUnitIdentifier) plus the CLDR units with a
# dedicated "-per-" name that a sanctioned pair spells.
SANCTIONED = ["acre", "bit", "byte", "celsius", "centimeter", "day", "degree", "fahrenheit",
              "fluid-ounce", "foot", "gallon", "gigabit", "gigabyte", "gram", "hectare", "hour",
              "inch", "kilobit", "kilobyte", "kilogram", "kilometer", "liter", "megabit", "megabyte",
              "meter", "microsecond", "mile", "mile-scandinavian", "milliliter", "millimeter",
              "millisecond", "minute", "month", "nanosecond", "ounce", "percent", "petabyte",
              "pound", "second", "stone", "terabit", "terabyte", "week", "yard", "year"]
# Intl.DisplayNames type "dateTimeField" (weekOfYear reads "week", dayPeriod "dayperiod",
# timeZoneName "zone") and Intl.RelativeTimeFormat units.
FIELDS = ["era", "year", "quarter", "month", "week", "day", "weekday", "dayperiod", "hour", "minute",
          "second", "zone"]
RELATIVE = ["year", "quarter", "month", "week", "day", "hour", "minute", "second"]


def load(*parts):
    with open(os.path.join(SRC, *parts), encoding="utf-8") as f:
        return json.load(f)


def main_dirs(pkg):
    return sorted(os.listdir(os.path.join(SRC, pkg, "main")))


def check(value, inner=False):
    assert "\t" not in value and "\n" not in value, value
    assert not inner or (RS not in value and US not in value), value
    return value


parent_rules = load("cldr-core", "supplemental", "parentLocales.json")["supplemental"]["parentLocales"]
EXPLICIT = parent_rules["parentLocale"]
likely = load("cldr-core", "supplemental", "likelySubtags.json")["supplemental"]["likelySubtags"]


def likely_script(lang):
    full = likely.get(lang)
    if not full:
        return None
    parts = full.split("-")
    return parts[1] if len(parts) > 1 and len(parts[1]) == 4 else None


def parent(tag):
    if tag == "und":
        return None
    if tag in EXPLICIT:
        return EXPLICIT[tag]
    parts = tag.split("-")
    if len(parts) == 1:
        return "und"
    # nonlikelyScript: lang-Script whose script is not the language's likely one -> root.
    if len(parts) == 2 and len(parts[1]) == 4 and likely_script(parts[0]) != parts[1]:
        return "und"
    return "-".join(parts[:-1])


def truncation(tag):
    parts = tag.split("-")
    return "und" if len(parts) == 1 else "-".join(parts[:-1])


def emit(name, per_locale, extra_header=""):
    """per_locale: {locale: {key: value}} with fully resolved values. Dedupe against parents."""
    lines = []
    for loc in sorted(per_locale):
        entries = per_locale[loc]
        for key in sorted(entries):
            value = entries[key]
            p = parent(loc)
            inherited = None
            while p is not None:
                if p in per_locale and key in per_locale[p]:
                    inherited = per_locale[p][key]
                    break
                p = parent(p)
            if inherited == value:
                continue
            lines.append(f"{'root' if loc == 'und' else loc}\t{key}\t{check(value)}")
    lines.sort(key=lambda l: l.encode("utf-8"))
    path = os.path.join(OUT, name)
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(lines) + "\n")
    print(f"{name}: {len(lines)} lines, {os.path.getsize(path)} bytes")


def counts(obj, prefix):
    """{'one': ..., 'other': ...} from CLDR '<prefix>-count-<c>' keys (incl. explicit 0/1)."""
    out = {}
    for k, v in obj.items():
        if k.startswith(prefix + "-count-"):
            out[k[len(prefix) + 7:]] = v
    return out


def pairs(d):
    return RS.join(f"{check(k, True)}{US}{check(v, True)}" for k, v in sorted(d.items()))


def compact(d):
    """'1000-count-one[-alt-alphaNextToNumber]' -> '3/one[/alpha]' (power of ten)."""
    out = {}
    for k, v in d.items():
        num, _, rest = k.partition("-count-")
        count, _, alt = rest.partition("-alt-")
        key = f"{len(num) - 1}/{count}"
        if alt:
            assert alt == "alphaNextToNumber", k
            key += "/alpha"
        out[key] = v
    return pairs(out)


# ------------------------------------------------------------------ numbers
numbers = {}
for loc in main_dirs("cldr-numbers-full"):
    n = load("cldr-numbers-full", "main", loc, "numbers.json")["main"][loc]["numbers"]
    e = numbers.setdefault(loc, {})
    e["nu"] = n["defaultNumberingSystem"]
    e["mingroup"] = str(n.get("minimumGroupingDigits", "1"))
    for key, value in n.items():
        if not key.startswith("symbols-numberSystem-"):
            continue
        ns = key[len("symbols-numberSystem-"):]
        for sym in ["decimal", "group", "percentSign", "plusSign", "minusSign", "approximatelySign",
                    "exponential", "infinity", "nan", "timeSeparator", "perMille"]:
            if sym in value:
                e[f"{ns}/sym/{sym}"] = value[sym]
        dec = n.get(f"decimalFormats-numberSystem-{ns}", {})
        if "standard" in dec:
            e[f"{ns}/decimal"] = dec["standard"]
        for width in ["short", "long"]:
            data = dec.get(width, {}).get("decimalFormat")
            if data:
                e[f"{ns}/compact-{width}"] = compact(data)
        pct = n.get(f"percentFormats-numberSystem-{ns}", {})
        if "standard" in pct:
            e[f"{ns}/percent"] = pct["standard"]
        sci = n.get(f"scientificFormats-numberSystem-{ns}", {})
        if "standard" in sci:
            e[f"{ns}/scientific"] = sci["standard"]
        cur = n.get(f"currencyFormats-numberSystem-{ns}", {})
        for k in ["standard", "standard-alphaNextToNumber", "accounting", "accounting-alphaNextToNumber",
                  "currencyPatternAppendISO"]:
            if k in cur:
                e[f"{ns}/{k}"] = cur[k]
        if "short" in cur:
            e[f"{ns}/compact-currency"] = compact(cur["short"]["standard"])
        spacing = cur.get("currencySpacing")
        if spacing:
            e[f"{ns}/spacing"] = RS.join(check(spacing[s][k], True) for s in ["beforeCurrency", "afterCurrency"]
                                         for k in ["currencyMatch", "surroundingMatch", "insertBetween"])
        up = counts(cur, "unitPattern")
        if up:
            e[f"{ns}/currency-unit"] = pairs(up)
        misc = n.get(f"miscPatterns-numberSystem-{ns}", {})
        for k in ["approximately", "range"]:
            if k in misc:
                e[f"{ns}/{k}"] = misc[k]
# Currency symbols (ICU4X drops a symbol equal to the ISO code and then falls back to
# root's, e.g. fr JPY "JPY" -> "JP¥", so the symbols come from CLDR directly).
# Chromium's ICU data has no XXX ("unknown currency") entries: V8 renders the code.
for loc in main_dirs("cldr-numbers-full"):
    c = load("cldr-numbers-full", "main", loc, "currencies.json")["main"][loc]["numbers"]["currencies"]
    e = numbers[loc]
    for code, v in c.items():
        if code == "XXX":
            continue
        if "symbol" in v:
            e[f"cur/s/{code}"] = v["symbol"]
        if "symbol-alt-narrow" in v:
            e[f"cur/n/{code}"] = v["symbol-alt-narrow"]
emit("numbers.txt", numbers)
# The percent patterns and signs the NumberFormat of a build without the full tables writes.
emit("percent.txt", {loc: {k: v for k, v in e.items() if k.endswith(("/percent", "/sym/percentSign"))}
                     for loc, e in numbers.items()})

# ------------------------------------------------------------------ units
units = {}
for loc in main_dirs("cldr-units-full"):
    u = load("cldr-units-full", "main", loc, "units.json")["main"][loc]["units"]
    e = units.setdefault(loc, {})
    for width in ["long", "short", "narrow"]:
        table = u.get(width, {})
        by_short = {}
        for key, value in table.items():
            if not isinstance(value, dict):
                continue
            cat, _, name = key.partition("-")
            if name in SANCTIONED or ("-per-" in name and all(p in SANCTIONED for p in name.split("-per-"))):
                by_short.setdefault(name, []).append((cat, value))
        for name, found in by_short.items():
            assert len(found) == 1, (loc, width, name, [c for c, _ in found])
            cat, value = found[0]
            d = counts(value, "unitPattern")
            if "perUnitPattern" in value:
                d["per"] = value["perUnitPattern"]
            if d:
                e[f"{width}/{name}"] = pairs(d)
        if "per" in table:
            e[f"{width}/-per"] = table["per"]["compoundUnitPattern"]
    for k in ["hm", "hms", "ms"]:
        v = u.get(f"durationUnit-type-{k}")
        if v:
            e[f"duration/{k}"] = v["durationUnitPattern"]
emit("units.txt", units)

# ------------------------------------------------------------------ date fields: relative time and display names
fields = {}
for loc in main_dirs("cldr-dates-full"):
    f = load("cldr-dates-full", "main", loc, "dateFields.json")["main"][loc]["dates"]["fields"]
    e = fields.setdefault(loc, {})
    for width, suffix in [("long", ""), ("short", "-short"), ("narrow", "-narrow")]:
        for name in FIELDS:
            v = f.get(name + suffix)
            if v and "displayName" in v:
                e[f"name/{width}/{name}"] = v["displayName"]
        for name in RELATIVE:
            v = f.get(name + suffix)
            if not v:
                continue
            rel = {k[len("relative-type-"):]: s for k, s in v.items() if k.startswith("relative-type-")}
            if rel:
                e[f"rel/{width}/{name}"] = pairs(rel)
            for tense in ["future", "past"]:
                t = v.get(f"relativeTime-type-{tense}")
                if t:
                    e[f"{tense}/{width}/{name}"] = pairs(counts(t, "relativeTimePattern"))
emit("date_fields.txt", fields)

# ------------------------------------------------------------------ date-time interval patterns
# `<skeleton>` lists CLDR's intervalFormats patterns by greatest-difference field, in CLDR order:
# `field U+001F pattern`, or a bare `field` when its pattern equals the previous field's, joined
# by U+001E. `fallback` is intervalFormatFallback; `glue/<length>` is the dateTimeFormats pattern
# (not the atTime variant) that joins a date with a time interval.
def interval_entries(dtf):
    e = {}
    for skeleton, by_field in dtf["intervalFormats"].items():
        if skeleton == "intervalFormatFallback":
            e["fallback"] = by_field
            continue
        items, previous = [], None
        for field, pattern in by_field.items():
            items.append(check(field, True) if pattern == previous else f"{check(field, True)}{US}{check(pattern, True)}")
            previous = pattern
        e[skeleton] = RS.join(items)
    for length in ["full", "long", "medium", "short"]:
        e[f"glue/{length}"] = dtf[length]
    return e


def calendar_dtf(pkg, loc, cal):
    return load(pkg, "main", loc, f"ca-{cal}.json")["main"][loc]["dates"]["calendars"][cal]["dateTimeFormats"]


intervals = {loc: interval_entries(calendar_dtf("cldr-dates-full", loc, "gregorian"))
             for loc in main_dirs("cldr-dates-full")}
# `dateFormat/<length>`: the Gregorian dateStyle patterns, which ICU4X's compiled data carries from
# an older CLDR (en-NZ medium `d/MM/y` where CLDR 48 has `d MMM y`).
for loc in intervals:
    gregorian = load("cldr-dates-full", "main", loc, "ca-gregorian.json")["main"][loc]["dates"][
        "calendars"]["gregorian"]["dateFormats"]
    for length in ["full", "long", "medium", "short"]:
        intervals[loc][f"dateFormat/{length}"] = check(gregorian[length])
# `glue/atTime`: what joins a numeric date with one time (da `{1}, {0}`, its `glue/short` has no comma).
for loc in intervals:
    gregorian = load("cldr-dates-full", "main", loc, "ca-gregorian.json")["main"][loc]["dates"][
        "calendars"]["gregorian"]
    intervals[loc]["glue/atTime"] = check(gregorian["dateTimeFormats-atTime"]["standard"]["short"])
# `available/<skeleton>`: the Gregorian availableFormats of a weekday with a time, which ICU's
# pattern generator matches for `{weekday, hour, minute}` (de `E, HH:mm`, ja `H:mm (E)`) where
# ICU4X joins a weekday and a time with the date-time glue.
# NUMERIC_DATES are the candidates of a date of digits (`{year, month}` is `y-MM` in en-CA and
# `y/M` in zh-Hant), and TIMES of a time, alone or with its zone.
# `timeFormat/<length>` are candidates too, read before all others.
NUMERIC_DATES = ["y", "yM", "yMM", "yMd", "yMMdd", "M", "Md", "Mdd", "MMd", "MMdd", "d"]
TIMES = ["h", "hm", "hms", "H", "Hm", "Hms", "Hmm", "HHmm", "HHmmss",
         "hv", "hmv", "hmsv", "Hv", "Hmv", "Hmsv", "ms"]
for loc in intervals:
    available = calendar_dtf("cldr-dates-full", loc, "gregorian")["availableFormats"]
    for skeleton in ["Ehm", "EHm", "Ehms", "EHms", "Bh", "Bhm", "Bhms", *NUMERIC_DATES, *TIMES]:
        if skeleton in available:
            intervals[loc][f"available/{skeleton}"] = check(available[skeleton])
    styles = load("cldr-dates-full", "main", loc, "ca-gregorian.json")["main"][loc]["dates"][
        "calendars"]["gregorian"]["timeFormats"]
    for length in ["medium", "short"]:
        intervals[loc][f"timeFormat/{length}"] = check(styles[length])
    # The long style without the zone it ends in, where words stand beside the zone (bg `H:mm:ss 'ч'.`).
    zoned = styles["long"][:-1].rstrip() if styles["long"].endswith(" z") else styles["medium"]
    if zoned != styles["medium"] or "timeFormat/zoned" in intervals.get(loc.split("-")[0], {}):
        intervals[loc]["timeFormat/zoned"] = check(zoned)
    # The full style ends in `zzzz`; a row only where the rest differs (ja `H時mm分ss秒`).
    full = styles["full"].removesuffix(" zzzz")
    if full != styles["full"] and full != zoned:
        intervals[loc]["timeFormat/zonedFull"] = check(full)
# `dayPeriod/<width>/<period>`: the format-context flexible day periods and noon that a `dayPeriod`
# option writes (CLDR `B`, ICU4X has no data for them). am/pm come from ICU4X, and ICU writes no
# midnight. `root` `dayPeriodRules/<tag>` lists a rule set's periods as `period U+001F from-before`
# hours, or `noon U+001F 12`; ICU finds the set by truncating the locale, not by CLDR parents.
for loc in intervals:
    periods = load("cldr-dates-full", "main", loc, "ca-gregorian.json")["main"][loc]["dates"][
        "calendars"]["gregorian"]["dayPeriods"]["format"]
    for width in ["abbreviated", "wide", "narrow"]:
        for name, value in periods.get(width, {}).items():
            if name not in ("am", "pm", "midnight") and "-alt-" not in name:
                intervals[loc][f"dayPeriod/{width}/{name}"] = check(value)


def rule_hour(text):
    hour, _, minute = text.partition(":")
    assert minute == "00", text
    return hour.lstrip("0") or "0"


rule_sets = load("cldr-core", "supplemental", "dayPeriods.json")["supplemental"]["dayPeriodRuleSet"]
for tag, rules in rule_sets.items():
    items = []
    for name, rule in sorted(rules.items()):
        if name == "noon":
            assert rule == {"_at": "12:00"}, (tag, rule)
            items.append(f"noon{US}12")
        elif "_from" in rule:
            items.append(f"{name}{US}{rule_hour(rule['_from'])}-{rule_hour(rule['_before'])}")
    intervals.setdefault("und", {})[f"dayPeriodRules/{tag}"] = RS.join(items)

# Other calendars: `<calendar>/<key>`, resolved by the runtime as the chain's `<calendar>/<key>`,
# else its `generic/<key>`, else the Gregorian `<key>`. An entry is written only where that
# lookup would otherwise miss the locale's value, so a calendar costs its differences from the
# locale's generic calendar, and generic its differences from Gregorian.
# The islamic variants and ethioaa share their base calendar's patterns (asserted below); the
# runtime reads them under the base name.
CALENDARS = ["buddhist", "coptic", "ethiopic", "hebrew", "indian", "islamic", "japanese", "persian",
             "roc"]
SAME_AS = {"islamic-civil": "islamic", "islamic-rgsa": "islamic", "islamic-tbla": "islamic",
           "islamic-umalqura": "islamic", "ethiopic-amete-alem": "ethiopic"}
truth = {"generic": {loc: interval_entries(calendar_dtf("cldr-dates-full", loc, "generic"))
                     for loc in intervals}}
for cal in CALENDARS:
    pkg = f"cldr-cal-{cal.split('-')[0]}-full"
    truth[cal] = {loc: interval_entries(calendar_dtf(pkg, loc, cal)) for loc in main_dirs(pkg)}
for cal, base in SAME_AS.items():
    pkg = f"cldr-cal-{base}-full"
    assert all(interval_entries(calendar_dtf(pkg, loc, cal)) == truth[base][loc] for loc in main_dirs(pkg)), cal
# `<calendar>/absent`: the Gregorian skeletons the calendar lacks at that locale (`-` for none), which
# the runtime skips when it falls back to Gregorian keys (th buddhist has no `yMMMMd`).
def skeletons(e):
    return {k for k in e if "/" not in k and k != "fallback"}


for cal, by_loc in truth.items():
    for loc, e in by_loc.items():
        absent = sorted(skeletons(intervals.get(loc, {})) - skeletons(e))
        e["absent"] = RS.join(absent) if absent else "-"
written = {}


def chain_of(loc):
    out = []
    while loc is not None:
        out.append(loc)
        loc = parent(loc)
    return out


def resolve(loc, key, forms):
    for form in forms:
        for p in chain_of(loc):
            v = written.get(p, {}).get(form + key) if form else intervals.get(p, {}).get(key)
            if v is not None:
                return v
    return None


for loc in sorted(intervals, key=lambda l: len(chain_of(l))):
    for cal in ["generic"] + CALENDARS:
        forms = [f"{cal}/", "generic/", ""] if cal != "generic" else ["generic/", ""]
        for key, value in truth[cal].get(loc, {}).items():
            if resolve(loc, key, forms) != value:
                written.setdefault(loc, {})[f"{cal}/{key}"] = value
for loc, e in written.items():
    intervals.setdefault(loc, {}).update(e)
emit("intervals.txt", intervals)

# ------------------------------------------------------------------ calendar display names, locale display patterns
calendars = {}
for loc in main_dirs("cldr-localenames-full"):
    p = os.path.join(SRC, "cldr-localenames-full", "main", loc, "localeDisplayNames.json")
    if not os.path.exists(p):
        continue
    ldn = load("cldr-localenames-full", "main", loc, "localeDisplayNames.json")["main"][loc]["localeDisplayNames"]
    e = calendars.setdefault(loc, {})
    for k, v in ldn.get("types", {}).get("calendar", {}).items():
        e[f"calendar/{k}"] = v
    for k, v in ldn.get("localeDisplayPattern", {}).items():
        e[f"pattern/{k}"] = v
    # Region names (ICU4X's region data lacks some -alt-short names, e.g. en "US").
    # Chromium's ICU data differs from CLDR in two ways V8 shows: HK and MO use
    # the short name in every style, and the numeric World code 001 has no name.
    tp = os.path.join(SRC, "cldr-localenames-full", "main", loc, "territories.json")
    terr = load("cldr-localenames-full", "main", loc, "territories.json")["main"][loc]["localeDisplayNames"]["territories"] if os.path.exists(tp) else {}
    for k, v in terr.items():
        code, _, alt = k.partition("-alt-")
        if code == "001" or alt not in ("", "short"):
            continue
        if code in ("HK", "MO") and alt == "" and f"{code}-alt-short" in terr:
            v = terr[f"{code}-alt-short"]
        e[f"region/{alt or 'long'}/{code}"] = v
emit("display_names.txt", calendars)

# ------------------------------------------------------------------ parent locales that are not truncation
all_locales = set(numbers) | set(units) | set(fields) | set(intervals) | set(calendars)
rows = []
for loc in sorted(all_locales):
    p = parent(loc)
    if p is not None and p != truncation(loc):
        rows.append(f"{loc}\t{'root' if p == 'und' else p}")
with open(os.path.join(OUT, "parents.txt"), "w", encoding="utf-8", newline="\n") as f:
    f.write("\n".join(rows) + "\n")
print(f"parents.txt: {len(rows)} lines")
