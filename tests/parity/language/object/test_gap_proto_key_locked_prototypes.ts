// DEC 250 + G1: the `__proto__` accessor of Object.prototype is fixed, and no
// locked built-in prototype gains an own "__proto__". Node admits all of these
// writes; a compiled program meets a TypeError (Reflect.defineProperty: false).
function tryit(name: string, f: () => unknown): void {
  try {
    const r = f();
    console.log(name + ": ok " + String(r));
  } catch (e) {
    console.log(name + ": throw " + (e as Error).constructor.name + ": " + (e as Error).message);
  }
}
const k = ["__", "proto", "__"].join("");
const data = { value: 7, writable: true, enumerable: true, configurable: true };

tryit("object delete", () => delete (Object.prototype as any).__proto__);
tryit("object define", () => Object.defineProperty(Object.prototype, k, data) === Object.prototype);
tryit("object reflect", () => Reflect.defineProperty(Object.prototype, k, data));
tryit("array define", () => Object.defineProperty(Array.prototype, "__proto__", data) === Array.prototype);
tryit("array define computed", () => Object.defineProperty(Array.prototype, k, data) === Array.prototype);
tryit("array defineProperties", () => Object.defineProperties(Array.prototype, { [k]: data }) === Array.prototype);
tryit("array reflect", () => Reflect.defineProperty(Array.prototype, k, data));
tryit("array defineGetter", () => {
  (Array.prototype as any).__defineGetter__(k, () => 1);
  return 1;
});
tryit("array defineSetter", () => {
  (Array.prototype as any).__defineSetter__(k, (_v: unknown) => {});
  return 1;
});
tryit("map define", () => Object.defineProperty(Map.prototype, k, data) === Map.prototype);
tryit("promise define", () => Object.defineProperty(Promise.prototype, k, data) === Promise.prototype);
tryit("string define", () => Object.defineProperty(String.prototype, k, data) === String.prototype);
tryit("function define", () => Object.defineProperty(Function.prototype, k, data) === Function.prototype);
tryit("map reflect", () => Reflect.defineProperty(Map.prototype, k, data));
tryit("array assign primitive", () => Object.assign(Array.prototype, JSON.parse('{"__proto__": 5}')) === Array.prototype);
tryit("array own keys", () => Object.getOwnPropertyNames(Array.prototype).includes(k));
tryit("map own keys", () => Object.getOwnPropertyNames(Map.prototype).includes(k));

// What still works: an own "__proto__" on ordinary objects, the setter on
// arrays and maps, a new member that is not "__proto__" on Map.prototype.
const p = { m: 1 };
tryit("array setter", () => {
  const a: any = [];
  a.__proto__ = p;
  return Object.getPrototypeOf(a) === p && Object.keys(a).length === 0;
});
tryit("map setter", () => {
  const m: any = new Map();
  m.__proto__ = p;
  return Object.getPrototypeOf(m) === p;
});
tryit("plain define", () => {
  const o: any = {};
  Object.defineProperty(o, k, data);
  return Object.keys(o).join(",") + " " + o.__proto__;
});
tryit("map other member", () => {
  Object.defineProperty(Map.prototype, "g1extra", { value: 3, configurable: true });
  return (new Map() as any).g1extra;
});
