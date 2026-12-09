// Intl.Locale keeps its state in internal slots: no own keys; the eleven
// component accessors are prototype getters and the methods live on
// Intl.Locale.prototype. A subclass shares the slot record of the instance
// its parent constructor built without writing through inherited getters.
function own(o: any): string {
  return Reflect.ownKeys(o).map(String).sort().join(",");
}

const full: any = new Intl.Locale("zh-Hant-TW", {
  hourCycle: "h24",
  numeric: true,
  calendar: "gregory",
  caseFirst: "upper",
  collation: "pinyin",
  numberingSystem: "latn",
  firstDayOfWeek: "mon",
});

console.log("own:", JSON.stringify(own(full)));
console.log("getOwnPropertyNames:", JSON.stringify(Object.getOwnPropertyNames(full)));
console.log("keys:", Object.keys(full).length, JSON.stringify(full));
const forIn: string[] = [];
for (const k in full) forIn.push(k);
console.log("for-in:", JSON.stringify(forIn.join(",")));
console.log(
  "hasOwn:",
  full.hasOwnProperty("baseName"),
  full.hasOwnProperty("language"),
  full.hasOwnProperty("toString"),
  full.hasOwnProperty("__intlKind"),
  "__localeFull" in full,
);
console.log("spread:", own({ ...full }), own(Object.assign({}, full)));
console.log("desc:", Object.getOwnPropertyDescriptor(full, "baseName") === undefined);

console.log(
  "getters:",
  full.baseName,
  full.language,
  full.script,
  full.region,
  full.calendar,
  full.caseFirst,
  full.collation,
  full.hourCycle,
  full.numberingSystem,
  full.numeric,
  full.firstDayOfWeek,
);

const bare: any = new Intl.Locale("en");
console.log(
  "bare:",
  bare.baseName,
  bare.language,
  bare.script,
  bare.region,
  bare.calendar,
  bare.caseFirst,
  bare.collation,
  bare.hourCycle,
  bare.numberingSystem,
  bare.numeric,
  bare.firstDayOfWeek,
);

const proto = Intl.Locale.prototype as any;
console.log(
  "proto methods:",
  full.toString === proto.toString,
  full.maximize === proto.maximize,
  full.minimize === proto.minimize,
  full.getCalendars === proto.getCalendars,
  full.getCollations === proto.getCollations,
  full.getHourCycles === proto.getHourCycles,
  full.getNumberingSystems === proto.getNumberingSystems,
  full.getTimeZones === proto.getTimeZones,
  full.getTextInfo === proto.getTextInfo,
  full.getWeekInfo === proto.getWeekInfo,
);

console.log("toString:", full.toString(), String(full), `${full}`);
const baseNameGetter = Object.getOwnPropertyDescriptor(Intl.Locale.prototype, "baseName")!.get!;
console.log("getter call:", baseNameGetter.call(full));
try {
  baseNameGetter.call({});
} catch (e: any) {
  console.log("foreign getter:", e.name);
}
try {
  const detached = full.toString;
  detached();
} catch (e: any) {
  console.log("detached toString:", e.name);
}

// Strict-mode assignment to getter-only inherited property throws TypeError.
try {
  (function () {
    "use strict";
    full.baseName = "xx";
  })();
  console.log("strict set: no throw");
} catch (e: any) {
  console.log("strict set:", e.name, full.baseName, own(full));
}

// Subclassing Intl.Locale (#15984).
class MyLocale extends Intl.Locale {
  tagExtra = 42;
  hello() {
    return "hi " + this.language;
  }
}

const ml: any = new MyLocale("en-US");
console.log(
  "subclass repro:",
  ml.hello(),
  ml.toString(),
  ml instanceof MyLocale,
  ml instanceof Intl.Locale,
);
console.log(
  "subclass proto & own:",
  Object.getPrototypeOf(ml) === MyLocale.prototype,
  own(ml),
  ml.tagExtra,
);
console.log("subclass getters:", ml.baseName, ml.language, ml.script, ml.region, ml.numeric);

const mlOpts: any = new MyLocale("zh-Hant-TW", { hourCycle: "h24", numeric: true });
console.log(
  "subclass opts:",
  mlOpts.baseName,
  mlOpts.language,
  mlOpts.script,
  mlOpts.region,
  mlOpts.hourCycle,
  mlOpts.numeric,
  mlOpts.toString(),
);

// Locale-info methods on a subclass instance.
const mlFr: any = new MyLocale("fr-FR", { calendar: "gregory", numberingSystem: "latn", hourCycle: "h23" });
console.log(
  "subclass info:",
  mlFr.getCalendars().join(","),
  mlFr.getCollations().join(","),
  mlFr.getHourCycles().join(","),
  mlFr.getNumberingSystems().join(","),
  mlFr.getTimeZones().join(","),
  mlFr.getTextInfo().direction,
  mlFr.getWeekInfo().firstDay,
  mlFr.getWeekInfo().weekend.join(","),
);

// maximize / minimize return a plain Intl.Locale (%Intl.Locale.prototype%).
const maxMl = ml.maximize();
const minMl = maxMl.minimize();
console.log(
  "subclass max/min:",
  maxMl.toString(),
  maxMl instanceof Intl.Locale,
  maxMl instanceof MyLocale,
  Object.getPrototypeOf(maxMl) === Intl.Locale.prototype,
  minMl.toString(),
  minMl instanceof Intl.Locale,
  minMl instanceof MyLocale,
  Object.getPrototypeOf(minMl) === Intl.Locale.prototype,
);

// Constructing from an existing Locale or subclass instance reads [[Locale]]
// directly without invoking a subclass-overridden toString().
class CustomToStringLocale extends Intl.Locale {
  toString() {
    return "de-DE";
  }
}
const custom = new CustomToStringLocale("en-US");
console.log(
  "override toString:",
  custom.toString(),
  String(custom),
  new Intl.Locale(custom).toString(),
  new MyLocale(custom).toString(),
  Intl.getCanonicalLocales(custom).join(","),
  new Intl.Collator(custom).resolvedOptions().locale,
);

// Reflect.construct targeting a subclass.
const rc: any = Reflect.construct(Intl.Locale, ["fr-FR"], MyLocale);
console.log(
  "Reflect.construct:",
  rc.baseName,
  rc.hello(),
  rc instanceof MyLocale,
  rc instanceof Intl.Locale,
  Object.getPrototypeOf(rc) === MyLocale.prototype,
  own(rc),
);

// A plain object carrying look-alike keys is not a Locale: the brand is the
// private slot record, never an own property.
const forged: any = { __intlKind: "Locale", __localeFull: "en-US", baseName: "en-US" };
for (const [label, run] of [
  ["toString", () => proto.toString.call(forged)],
  ["maximize", () => proto.maximize.call(forged)],
  ["getWeekInfo", () => proto.getWeekInfo.call(forged)],
  ["baseName getter", () => baseNameGetter.call(forged)],
] as [string, () => unknown][]) {
  try {
    console.log("forged " + label + ":", run());
  } catch (e: any) {
    console.log("forged " + label + ":", e.name);
  }
}
try {
  console.log("forged ctor:", new Intl.Locale(forged).toString());
} catch (e: any) {
  console.log("forged ctor:", e.name);
}
try {
  console.log("forged canonical:", Intl.getCanonicalLocales(forged as any).join(","));
} catch (e: any) {
  console.log("forged canonical:", e.name);
}
