// Every site that takes a number, a date or a BigInt from an array runs
// ToPrimitive (7.1.1): an own, a subclass and an inherited `join`, `toString`,
// `valueOf` and `Symbol.toPrimitive` count.
const sites: Record<string, (a: any) => any> = {
  Number: (a) => Number(a), "new Number": (a) => new Number(a).valueOf(), isNaN: (a) => isNaN(a), isFinite: (a) => isFinite(a),
  plus: (a) => +a, minus: (a) => -a, times: (a) => a * 1, or: (a) => a | 0, "==": (a) => a == "7", "<": (a) => a < 8,
  parseInt: (a) => parseInt(a), parseFloat: (a) => parseFloat(a), max: (a) => Math.max(a), min: (a) => Math.min(a, 100),
  hypot: (a) => Math.hypot(a), floor: (a) => Math.floor(a), BigInt: (a) => BigInt(a), asIntN: (a) => BigInt.asIntN(8, a),
  UTC: (a) => Date.UTC(2020, a), setTime: (a) => new Date(0).setTime(a), charAt: (a) => "abcdefghijk".charAt(a),
  repeat: (a) => "x".repeat(a), toFixed: (a) => (1).toFixed(a), radix: (a) => (255).toString(a),
  at: (a) => [1, 2, 3, 4, 5, 6, 7, 8, 9].at(a), Uint8Array: (a) => new Uint8Array([a])[0],
  DataView: (a) => { const v = new DataView(new ArrayBuffer(1)); v.setInt8(0, a); return v.getInt8(0); },
};
function show(name: string, make: () => any) {
  const out: string[] = [];
  for (const k of Object.keys(sites)) {
    let r: string;
    try { r = String(sites[k](make())); } catch (e: any) { r = e.name; }
    out.push(k + "=" + r);
  }
  console.log(name + ": " + out.join(" "));
}
const methods: [string, PropertyKey, () => any][] = [
  ["join", "join", () => "7"], ["toString", "toString", () => "7"], ["valueOf", "valueOf", () => 7], ["toPrimitive", Symbol.toPrimitive, () => 7],
];
show("plain", () => [7]);
show("two", () => [3, 4]);
for (const [name, key, fn] of methods) {
  show("own " + name, () => { const a: any = [3, 4]; a[key] = fn; return a; });
  class Sub extends Array {}
  Object.defineProperty(Sub.prototype, key, { value: fn });
  show("subclass " + name, () => Sub.from([3, 4]));
  show("inherited " + name, () => Object.setPrototypeOf([3, 4], Object.create(Array.prototype, { [key]: { value: fn } })));
}
// `new Date(value)` parses a primitive string (21.4.2.1), so an array too.
const day = (a: any) => new Date(a).getTime();
const own: any = [1];
own.join = () => "2020-01-02";
const num: any = [1];
num.valueOf = () => 9;
console.log(day(["2020-01-02"]), day([]), day(own), day(num), Reflect.construct(Date, [["2020-01-02"]]).getTime());
let calls = 0;
const counted: any = [1];
counted.join = () => { calls++; return "7"; };
console.log(Number(counted), isNaN(counted), Math.max(counted), calls);
