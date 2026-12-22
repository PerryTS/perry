// Intl.DurationFormat.prototype methods stay replaceable (owner 2026-12-22): @js-temporal/polyfill
// replaces format and formatToParts at import. The replacement runs on instances made before and after.
const IntlAny = Intl as any;
const P: any = IntlAny.DurationFormat.prototype;
const opts = { style: "long" };
const before: any = new IntlAny.DurationFormat("en", opts);
const d = { hours: 1, minutes: 1 };
const native = { format: P.format, formatToParts: P.formatToParts, resolvedOptions: P.resolvedOptions } as any;
function show(label: string) {
  const after: any = new IntlAny.DurationFormat("en", opts);
  for (const [n, o] of [["before", before], ["after", after]] as any) {
    let r: string;
    try { r = String(o.format(d)) + " | " + JSON.stringify(o.formatToParts(d)).length + " | " + String(o.resolvedOptions().style); }
    catch (e: any) { r = e.name; }
    console.log(label + " " + n + ": " + r);
  }
}
function restore() {
  for (const k of Object.keys(native)) Object.defineProperty(P, k, { value: native[k], writable: true, enumerable: false, configurable: true });
}
console.log(["format", "formatToParts", "resolvedOptions"].map((k) => Object.hasOwn(before, k)).join());
show("built-in");

// The polyfill's shape: wrap the originals.
P.format = function (this: any, x: any) { P.resolvedOptions.call(this); return "wrapped " + native.format.call(this, x); };
P.formatToParts = function (this: any, x: any) { return native.formatToParts.call(this, x).slice(0, 1); };
show("dot");
restore();
show("restored");

const mine = (s: string) => function (this: any, x: any) { return s + " " + x.hours + " " + (this instanceof IntlAny.DurationFormat); };
// An unknown receiver and an unknown key.
const pool: any[] = [{}, P, { format: 1 }];
const at = (n: number) => pool[(process.argv.length + n) % 3];
let holder: any = null;
for (let i = 0; i < 3; i++) if (typeof at(i).format === "function") holder = at(i);
const key: any = Object.getOwnPropertyNames(P).filter((k) => k.length === 6)[0];
holder.format = mine("unknown receiver");
show("unknown receiver");
restore();
P[key] = mine("unknown key");
show("unknown key");
restore();
holder[key] = mine("both unknown");
show("both unknown");
restore();

Object.defineProperty(P, "format", { value: mine("define"), configurable: true, writable: true });
show("define");
restore();
console.log(Reflect.set(P, "format", mine("reflect")));
show("Reflect.set");
restore();
Object.assign(P, { format: mine("assign"), resolvedOptions: () => ({ style: "assigned" }) });
show("assign");
restore();
Object.defineProperty(P, "format", { get() { return mine("getter"); }, configurable: true });
show("accessor");
restore();
console.log(delete P.format, "format" in before);
show("deleted");
restore();
show("restored again");
class Sub extends IntlAny.DurationFormat { }
P.format = mine("inherited");
console.log((new Sub("en", opts) as any).format(d));
console.log(Object.prototype.toString.call(before), P.constructor === IntlAny.DurationFormat, IntlAny.DurationFormat.supportedLocalesOf("en").join());
