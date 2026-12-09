// A `class X extends Temporal.<Type>` instance carries the Temporal internal
// slots, so every inherited prototype getter and method accepts it as `this`:
// direct reads, method calls, `.call` through the prototype, string coercion,
// JSON, and `instanceof`. Results of methods are base-type values (subclassing
// is ignored by Temporal). A plain object, an object that merely inherits from
// a subclass instance, or a Temporal value or subclass instance of another
// Temporal type, still fails the brand check.
const T: any = (globalThis as any).Temporal;

function show(label: string, f: () => unknown): void {
  try {
    console.log(label, f());
  } catch (e) {
    console.log(label, "threw", (e as Error).constructor.name);
  }
}

class MyDate extends T.PlainDate {}
const d = new MyDate(2020, 1, 2);
show("PlainDate getters", () => [d.year, d.month, d.day, d.dayOfWeek, d.inLeapYear].join());
show("PlainDate String", () => String(d));
show("PlainDate toString", () => d.toString());
show("PlainDate toJSON", () => JSON.stringify({ d }));
show("PlainDate add", () => d.add({ days: 30 }).toString());
show("PlainDate add result proto", () => Object.getPrototypeOf(d.add({ days: 1 })) === T.PlainDate.prototype);
show("PlainDate equals", () => d.equals(new T.PlainDate(2020, 1, 2)));
show("PlainDate getter .call", () => Object.getOwnPropertyDescriptor(T.PlainDate.prototype, "year")!.get!.call(d));
show("PlainDate method .call", () => T.PlainDate.prototype.toString.call(d));
show("PlainDate instanceof", () => [d instanceof MyDate, d instanceof T.PlainDate].join());

class MyTime extends T.PlainTime {}
const t = new MyTime(13, 45, 7);
show("PlainTime getters", () => [t.hour, t.minute, t.second].join());
show("PlainTime String", () => `${t}`);
show("PlainTime add", () => t.add({ hours: 12 }).toString());
show("PlainTime instanceof", () => [t instanceof MyTime, t instanceof T.PlainTime].join());

class MyDateTime extends T.PlainDateTime {}
const dt = new MyDateTime(2021, 6, 15, 8, 30);
show("PlainDateTime getters", () => [dt.year, dt.month, dt.day, dt.hour, dt.minute].join());
show("PlainDateTime toJSON", () => dt.toJSON());
show("PlainDateTime toPlainDate", () => dt.toPlainDate().toString());
show("PlainDateTime instanceof", () => [dt instanceof MyDateTime, dt instanceof T.PlainDateTime].join());

class MyYearMonth extends T.PlainYearMonth {}
const ym = new MyYearMonth(2024, 2);
show("PlainYearMonth getters", () => [ym.year, ym.month, ym.daysInMonth, ym.inLeapYear].join());
show("PlainYearMonth String", () => String(ym));
show("PlainYearMonth instanceof", () => [ym instanceof MyYearMonth, ym instanceof T.PlainYearMonth].join());

class MyMonthDay extends T.PlainMonthDay {}
const md = new MyMonthDay(12, 25);
show("PlainMonthDay getters", () => [md.monthCode, md.day].join());
show("PlainMonthDay String", () => String(md));
show("PlainMonthDay toPlainDate", () => md.toPlainDate({ year: 2030 }).toString());
show("PlainMonthDay instanceof", () => [md instanceof MyMonthDay, md instanceof T.PlainMonthDay].join());

class MyInstant extends T.Instant {}
const i = new MyInstant(1_000_000_000_000_000_000n);
show("Instant getters", () => [i.epochMilliseconds, String(i.epochNanoseconds)].join());
show("Instant String", () => String(i));
show("Instant add", () => i.add({ hours: 1 }).toString());
show("Instant instanceof", () => [i instanceof MyInstant, i instanceof T.Instant].join());

class MyZoned extends T.ZonedDateTime {}
const z = new MyZoned(0n, "UTC");
show("ZonedDateTime getters", () => [z.year, z.month, z.day, z.timeZoneId, z.offset].join());
show("ZonedDateTime String", () => String(z));
show("ZonedDateTime toPlainDate", () => z.toPlainDate().toString());
show("ZonedDateTime instanceof", () => [z instanceof MyZoned, z instanceof T.ZonedDateTime].join());

class MyDuration extends T.Duration {}
const du = new MyDuration(1, 2, 0, 3, 4);
show("Duration getters", () => [du.years, du.months, du.days, du.hours, du.sign, du.blank].join());
show("Duration String", () => String(du));
show("Duration negated", () => du.negated().toString());
show("Duration instanceof", () => [du instanceof MyDuration, du instanceof T.Duration].join());

show("plain object getter", () => Object.getOwnPropertyDescriptor(T.PlainDate.prototype, "year")!.get!.call({}));
show("plain object method", () => T.PlainDate.prototype.toString.call({}));
show("wrong brand getter", () => Object.getOwnPropertyDescriptor(T.PlainTime.prototype, "hour")!.get!.call(d));
show("wrong kind subclass method", () => T.PlainDate.prototype.toString.call(du));
show("wrong kind subclass getter", () => Object.getOwnPropertyDescriptor(T.PlainDate.prototype, "day")!.get!.call(dt));
show("wrong kind cell method", () => T.PlainDate.prototype.toString.call(new T.Duration(1)));
show("wrong kind cell getter", () => Object.getOwnPropertyDescriptor(T.PlainTime.prototype, "hour")!.get!.call(new T.PlainDateTime(2020, 1, 1, 5)));
show("wrong kind cell equals", () => T.PlainDate.prototype.equals.call(new T.PlainDateTime(2020, 1, 1), new T.PlainDate(2020, 1, 1)));
show("member reflection", () => Object.getOwnPropertyNames(T.PlainDate.prototype.toString).join() + " " + Object.getOwnPropertyNames(Object.getOwnPropertyDescriptor(T.PlainDate.prototype, "year")!.get).join());
const heir = Object.create(d);
show("heir getter", () => heir.year);
show("heir String", () => String(heir));
show("heir method .call", () => T.PlainDate.prototype.toString.call(heir));
show("heir instanceof", () => heir instanceof T.PlainDate);
show("heir compare", () => T.PlainDate.compare(heir, d));
show("proto heir instanceof", () => Object.create(T.PlainDate.prototype) instanceof T.PlainDate);
show("cross-kind instanceof", () => [d instanceof T.PlainTime, new T.Duration(1) instanceof T.PlainDate].join());
