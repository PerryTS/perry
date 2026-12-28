// A typed array, Buffer, Map or Set that reaches a method call as a parameter,
// an element, a property or a captured value answers with its own methods.
const show = (label: string, run: () => unknown) => {
  let out: string;
  try {
    const value = run();
    out = ArrayBuffer.isView(value)
      ? `${value.constructor.name} ${Array.from(value as unknown as ArrayLike<number>).join()}`
      : String(value);
  } catch (e) {
    out = `${(e as Error).name}: ${(e as Error).message}`;
  }
  console.log(label, out);
};

function float64(a: Float64Array) {
  show("sort", () => a.sort());
  show("at", () => a.at(-1));
  show("toSorted", () => a.toSorted((x, y) => y - x));
  show("toReversed", () => a.toReversed());
  show("with", () => a.with(1, 9));
  show("findLast", () => a.findLast((x) => x < 3));
  show("findLastIndex", () => a.findLastIndex((x) => x < 3));
}
float64(new Float64Array([3, 1, 2]));
float64(new Float64Array(new Float64Array([3, 1, 2]).buffer));
float64(Float64Array.from([3, 1, 2]));

function views(make: (values: number[]) => any) {
  const receivers: [string, (values: number[]) => any][] = [
    ["parameter", make],
    ["element", (v) => [make(v)][0]],
    ["property", (v) => ({ view: make(v) }).view],
    ["map value", (v) => new Map([[0, make(v)]]).get(0)],
  ];
  for (const [where, get] of receivers) {
    const view = get([3, 1, 2]);
    console.log(where, view.constructor.name);
    show("sort", () => view.sort());
    show("at", () => view.at(0));
    show("toSorted", () => view.toSorted((x: any, y: any) => (x < y ? 1 : -1)));
    show("toReversed", () => view.toReversed());
    show("findLast", () => view.findLast((x: any) => x < 3));
    show("findLastIndex", () => view.findLastIndex((x: any) => x < 3));
    show("indexOf", () => view.indexOf(view[1]));
    // The name of the receiver in the message differs from Node, so only the error's name.
    try {
      view.noSuchMethod();
    } catch (e) {
      console.log("missing", (e as Error).name);
    }
  }
}
for (const View of [
  Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array,
  Int32Array, Uint32Array, Float32Array, Float64Array,
]) {
  views((values) => new View(values));
  views((values) => new View(new SharedArrayBuffer(3 * View.BYTES_PER_ELEMENT)).fill(values[0]));
  views((values) => new View([0, ...values]).subarray(1));
}
views((values) => new BigInt64Array(values.map(BigInt)));
views((values) => new BigUint64Array(values.map(BigInt)));
for (const View of [Int8Array, Uint8Array, Float32Array, Float64Array]) {
  show("with", () => (new View([3, 1, 2]) as any).with(0, 7));
}

function bytes(b: Buffer, any: any) {
  show("readUInt8", () => b.readUInt8(1));
  show("readUInt8", () => any.readUInt8(1));
  show("readUInt16LE", () => any.readUInt16LE(0));
  show("toString", () => any.toString("hex"));
  show("indexOf", () => any.indexOf(2));
  show("at", () => any.at(-1));
  show("sort", () => any.sort());
  show("equals", () => any.equals(b));
}
for (const make of [
  () => Buffer.from([3, 1, 2]),
  () => Buffer.alloc(3, 5),
  () => Buffer.allocUnsafe(3).fill(6),
  () => Buffer.from([0, 3, 1, 2]).subarray(1),
  () => Buffer.from(new Uint8Array([3, 1, 2]).buffer),
]) {
  const buffer = make();
  bytes(buffer, buffer);
}

function collections(map: Map<string, number>, set: Set<number>, anyMap: any, anySet: any) {
  show("map.get", () => map.get("a"));
  show("map.get", () => anyMap.get("a"));
  show("map.has", () => anyMap.has("b"));
  show("map.set", () => anyMap.set("b", 2) === map);
  show("map.size", () => anyMap.size);
  show("map.delete", () => anyMap.delete("b"));
  show("map.keys", () => [...anyMap.keys()]);
  show("set.has", () => set.has(1));
  show("set.has", () => anySet.has(2));
  show("set.add", () => anySet.add(2) === set);
  show("set.values", () => [...anySet.values()]);
  show("set.delete", () => anySet.delete(2));
  anyMap.forEach((value: number, key: string) => console.log("map.forEach", key, value));
  anySet.forEach((value: number) => console.log("set.forEach", value));
  show("map.add", () => anyMap.add(1));
  show("set.get", () => anySet.get(1));
}
const map = new Map([["a", 1]]);
const set = new Set([1]);
collections(map, set, map, set);

const large: any[] = [new Float64Array(100000), Buffer.alloc(200000, 1), new Uint8Array(200000)];
for (const view of large) {
  view[view.length - 1] = 4;
  show("at", () => view.at(-1));
  show("findLastIndex", () => view.findLastIndex((x: number) => x === 0));
}

const dataView: any = new DataView(new ArrayBuffer(8));
show("setInt16", () => dataView.setInt16(0, 258));
show("getUint8", () => dataView.getUint8(1));
const arrayBuffer: any = new Uint8Array([1, 2, 3]).buffer;
show("slice", () => arrayBuffer.slice(1).byteLength);
const shared: any = new SharedArrayBuffer(4);
show("slice", () => shared.slice(1).byteLength);
