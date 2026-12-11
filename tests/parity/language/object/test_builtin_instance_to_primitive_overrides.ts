// ToPrimitive (7.1.1) and OrdinaryToPrimitive (7.1.1.1) read `@@toPrimitive`,
// `valueOf` and `toString` through [[Get]]: an own property of a built-in
// instance (data property or defineProperty) or a subclass method runs before
// the built-in conversion. Object.prototype.toString reads `@@toStringTag`
// the same way.

function kinds(): [string, any][] {
  return [
    ["ArrayBuffer", new ArrayBuffer(4)],
    ["SharedArrayBuffer", new SharedArrayBuffer(4)],
    ["DataView", new DataView(new ArrayBuffer(4))],
    ["Uint8Array", new Uint8Array([1, 2])],
    ["Float64Array", new Float64Array([1.5])],
    ["Buffer", Buffer.from("hi")],
    ["Map", new Map()],
    ["Set", new Set()],
    ["RegExp", /a/g],
    ["Promise", Promise.resolve(1)],
    ["Object", {}],
  ];
}

function run(fs: (() => any)[]): string {
  const out: string[] = [];
  for (const f of fs) {
    try {
      out.push(String(f()));
    } catch (e: any) {
      out.push("E:" + e.constructor.name);
    }
  }
  return out.join(" ");
}

for (const [n, o] of kinds()) {
  o.valueOf = function () { return 42; };
  console.log("own valueOf", n, run([() => +o, () => o + "", () => o * 2, () => o + 1]));
}

for (const [n, o] of kinds()) {
  Object.defineProperty(o, "toString", { configurable: true, value() { return "7"; } });
  Object.defineProperty(o, "valueOf", { configurable: true, value() { return this; } });
  console.log("own toString", n, run([() => +o, () => `${o}`, () => o + 1, () => String(o), () => o < 8]));
}

for (const [n, o] of kinds()) {
  Object.defineProperty(o, Symbol.toPrimitive, {
    configurable: true,
    value(h: string) { return h === "number" ? 5 : "five:" + h; },
  });
  console.log("own @@toPrimitive", n, run([() => +o, () => `${o}`, () => o + 1, () => String(o), () => o * 2]));
}

for (const [n, o] of kinds()) {
  Object.defineProperty(o, Symbol.toStringTag, { configurable: true, get() { return "Tagged"; } });
  console.log("own @@toStringTag", n, Object.prototype.toString.call(o));
}

class SpyAB extends ArrayBuffer {
  valueOf(): any { return 9; }
  toString(): any { return "spy"; }
}
class SpyU8 extends Uint8Array {
  valueOf(): any { return 9; }
}
class SpyMap extends Map {
  valueOf(): any { return 9; }
  get [Symbol.toStringTag]() { return "SpyMap"; }
}
const s1: any = new SpyAB(4), s2: any = new SpyU8(2), s3: any = new SpyMap();
console.log("subclass AB", run([() => +s1, () => s1 + "", () => `${s1}`]));
console.log("subclass U8", run([() => +s2, () => s2 + "", () => `${s2}`]));
console.log("subclass Map", run([() => +s3, () => s3 + "", () => Object.prototype.toString.call(s3)]));

// no override: the built-in conversions are unchanged
const ab: any = new ArrayBuffer(8), u8: any = new Uint8Array([3, 4]), buf: any = Buffer.from("ok");
console.log("plain", ab + "", `${u8}`, u8 + 1, buf + "!", `${buf}`, Object.prototype.toString.call(ab), +new Date(5), new Date(0) < new Date(1));

// an ArrayBuffer valueOf that writes through a view runs once per conversion
const plane = new Uint8Array(4);
let calls = 0;
Object.defineProperty(plane.buffer, "valueOf", {
  configurable: true,
  value(this: ArrayBuffer) { calls++; new Uint8Array(this)[0] = 100 + calls; return this; },
});
const key: any = JSON.parse('"buffer"');
console.log("view", (plane[key] as any) + "", plane[0], calls);
