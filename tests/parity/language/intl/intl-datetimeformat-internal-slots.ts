// A DateTimeFormat keeps its state in internal slots: no own keys; `format` is
// a prototype getter returning one bound function; the other members are
// prototype methods. A subclass shares the slots of the instance its parent
// constructor built.
function own(o: any): string {
  return Reflect.ownKeys(o).map(String).sort().join(",");
}

const d: any = new Intl.DateTimeFormat("en-US", { timeZone: "UTC", dateStyle: "medium" });
const epoch = new Date(0);
console.log("own:", JSON.stringify(own(d)));
console.log("keys:", Object.keys(d).length, JSON.stringify(d));
const forIn: string[] = [];
for (const k in d) forIn.push(k);
console.log("for-in:", JSON.stringify(forIn.join(",")));
console.log("hasOwn:", d.hasOwnProperty("format"), d.hasOwnProperty("formatToParts"),
  d.hasOwnProperty("resolvedOptions"));
console.log("spread:", own({ ...d }), own(Object.assign({}, d)));

console.log("typeof:", typeof d.format, d.format.length, JSON.stringify(d.format.name));
console.log("stable:", d.format === d.format);
const getter = Object.getOwnPropertyDescriptor(Intl.DateTimeFormat.prototype, "format")!.get!;
console.log("getter:", getter.call(d) === d.format);
const proto = Intl.DateTimeFormat.prototype as any;
console.log("proto methods:", d.formatToParts === proto.formatToParts,
  d.resolvedOptions === proto.resolvedOptions, d.formatRange === proto.formatRange,
  d.formatRangeToParts === proto.formatRangeToParts);
console.log("format:", d.format(epoch), [epoch].map(d.format).join(""));
console.log("parts:", d.formatToParts(epoch).map((p: any) => p.type).join(","));
const r = d.resolvedOptions();
console.log("resolved:", r.locale, r.timeZone, r.dateStyle);
console.log("toLocaleString:", epoch.toLocaleString("en-US", { timeZone: "UTC" }));

class MyDTF extends Intl.DateTimeFormat {}
const m: any = new MyDTF("en-US", { timeZone: "UTC" });
console.log("subclass:", m instanceof Intl.DateTimeFormat, m instanceof MyDTF, own(m));
console.log("subclass format:", m.format(epoch), m.formatToParts(epoch).length,
  m.resolvedOptions().timeZone);
try {
  getter.call({});
} catch (e: any) {
  console.log("foreign:", e.name);
}
