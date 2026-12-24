function describe(proto: any, name: string) {
  const d = Object.getOwnPropertyDescriptor(proto, name);
  console.log(name, typeof proto[name]);
  if (d) console.log(d.value.name, d.value.length, d.writable, d.enumerable, d.configurable);
}
for (const proto of [Map.prototype, WeakMap.prototype]) {
  describe(proto, "getOrInsert");
  describe(proto, "getOrInsertComputed");
}
function checkThrow(label: string, f: () => any) {
  try { f(); console.log(label, "no throw"); }
  catch (e: any) { console.log(label, e.name); }
}
const m: any = new Map();
console.log(typeof Map.prototype.getOrInsert);
console.log("miss", m.getOrInsert("a", 1), m.get("a"));
console.log("hit", m.getOrInsert("a", 2), m.get("a"));
m.set("u", undefined);
console.log("undefined", m.getOrInsert("u", 3), m.getOrInsertComputed("u", () => 4));
function compute(this: any, key: any) {
  console.log("callback", this === undefined, arguments.length, 1 / key);
  return 5;
}
console.log("zero", m.getOrInsertComputed(-0, compute), m.getOrInsertComputed(0, compute));
console.log("nan", m.getOrInsert(NaN, 6), m.getOrInsertComputed(NaN, compute));
checkThrow("hit", () => m.getOrInsertComputed("a", 0));
const observedKey = {
  get marker() { console.log("unexpected getter"); return 1; },
  valueOf() { console.log("unexpected valueOf"); return this.marker; }
};
m.set(observedKey, 42);
checkThrow("object key hit", () => m.getOrInsertComputed(observedKey, null));
m.delete(observedKey);
checkThrow("object key miss", () => m.getOrInsertComputed(observedKey, false));
const zeros: any = new Map();
zeros.getOrInsertComputed(-0, (key: number) => Object.is(key, 0));
console.log("positive zero", zeros.get(0), Object.is(zeros.keys().next().value, 0));
checkThrow("miss", () => m.getOrInsertComputed("b", {}));
checkThrow("callback", () => m.getOrInsertComputed("b", () => { throw new RangeError("stop"); }));
console.log("absent", m.has("b"));
console.log("insert", m.getOrInsertComputed("b", (key: string) => {
  m.set(key, 7);
  return 8;
}), m.get("b"), m.size);
class Derived extends Map {
  set(k: any, v: any): this { throw new Error("set override"); }
}
const sub: any = new Derived();
console.log("derived", sub.getOrInsert(1, 9), sub.getOrInsertComputed(2, (k: number) => k + 8), sub.size);
checkThrow("brand", () => Map.prototype.getOrInsert.call({}, 1, 2));
const w: any = new WeakMap();
const obj = {};
console.log("weak", w.getOrInsert(obj, 1), w.getOrInsert(obj, 2), w.getOrInsertComputed(obj, compute));
checkThrow("weak hit", () => w.getOrInsertComputed(obj, null));
checkThrow("weak key", () => w.getOrInsert(1, 2));
checkThrow("weak computed key", () => w.getOrInsertComputed(1, compute));
checkThrow("registered", () => w.getOrInsert(Symbol.for("registered"), 3));
checkThrow("registered computed", () => w.getOrInsertComputed(Symbol.for("registered"), compute));
checkThrow("string", () => w.getOrInsert("key", 3));
checkThrow("string computed", () => w.getOrInsertComputed("key", compute));
const sym = Symbol("key");
console.log("symbol", w.getOrInsert(sym, 4), w.get(sym));
const other = {};
console.log("weak insert", w.getOrInsertComputed(other, (key: any) => {
  w.set(key, 5);
  return key === other ? 6 : 7;
}), w.get(other));
checkThrow("object on hit", () => m.getOrInsertComputed("a", {}));
const direct = new Map();
console.log("direct", direct.getOrInsert(1, "first"), direct.getOrInsertComputed(2, () => "second"));
