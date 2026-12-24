function check(name: string, run: () => unknown) {
  try {
    run();
    console.log(name, "returned");
  } catch (e) {
    console.log(name, (e as Error).name);
  }
}

function methods(a: Uint8Array | Int32Array) {
  console.log("extent", a.length, a.byteLength, a.byteOffset, a[0]);
  check("subarray", () => a.subarray(0));
  check("negative offset", () => a.set([1], -1));
  check("set", () => a.set([1]));
  check("set source", () => new Uint8Array(4).set(a));
  check("set wide", () => new Int32Array(4).set(a));
  check("fill", () => a.fill(1));
  check("copyWithin", () => a.copyWithin(0, 1));
  check("indexOf", () => a.indexOf(1));
  check("lastIndexOf", () => a.lastIndexOf(1));
  check("includes", () => a.includes(1));
  check("at", () => a.at(0));
  check("map", () => a.map(x => x));
  check("filter", () => a.filter(x => x > 0));
  check("every", () => a.every(x => x > 0));
  check("some", () => a.some(x => x > 0));
  check("find", () => a.find(x => x > 0));
  check("findIndex", () => a.findIndex(x => x > 0));
  check("findLast", () => a.findLast(x => x > 0));
  check("findLastIndex", () => a.findLastIndex(x => x > 0));
  check("forEach", () => a.forEach(x => x));
  check("reduce", () => a.reduce((x, y) => x + y, 0));
  check("reduceRight", () => a.reduceRight((x, y) => x + y, 0));
  check("sort callback", () => a.sort((x, y) => x - y));
  check("toSorted callback", () => a.toSorted((x, y) => x - y));
  check("sort", () => a.sort());
  check("toSorted", () => a.toSorted());
  check("with", () => a.with(0, 1));
  check("toReversed", () => a.toReversed());
  check("reverse", () => a.reverse());
  check("join", () => a.join());
  check("toString", () => a.toString());
  check("toLocaleString", () => a.toLocaleString());
  check("Array.from", () => Array.from(a));
  check("keys", () => a.keys());
  check("entries", () => a.entries());
  check("values", () => a.values());
  check("construct bytes", () => new Uint8Array(a));
  check("construct ints", () => new Int32Array(a));
  check("slice", () => a.slice(0, 0));
}

const ab = new ArrayBuffer(16);
const bytes = new Uint8Array(ab, 2, 4);
const ints = new Int32Array(ab, 4, 2);
const view = new DataView(ab, 2);
const byteIterator = bytes.values();
const intIterator = ints.keys();
structuredClone(ab, { transfer: [ab] });
check("byte iterator", () => byteIterator.next());
check("int iterator", () => intIterator.next());
check("DataView get", () => view.getUint16(0));
check("DataView set", () => view.setUint16(0, 1));
check("DataView length", () => view.byteLength);
check("DataView offset", () => view.byteOffset);
methods(ints);
methods(bytes);

const owner = new Uint8Array(8);
owner.buffer.transfer();
check("owner slice", () => owner.slice(0, 4));
check("construct", () => new Uint8Array(owner));
check("from", () => Array.from(owner));
const empty = new Uint8Array(0);
console.log("live", empty.slice().length, empty.subarray().length, empty.includes(1));
const zero = new ArrayBuffer(0);
const emptyView = new DataView(zero);
const zeroBytes = new Uint8Array(zero);
check("live empty get", () => emptyView.getUint8(0));
zero.transfer();
check("empty get", () => emptyView.getUint8(0));
check("empty set", () => emptyView.setUint8(0, 0));
check("empty slice", () => zeroBytes.slice());

// The receiver was valid at entry. The subsequent indexed reads see
// undefined after the operand detaches it.
function detachDuringConversion(a: Uint8Array | Int16Array, b: Uint8Array | Int16Array) {
  const index = { valueOf() { a.buffer.transfer(); return 0; } };
  const separator = { toString() { b.buffer.transfer(); return "-"; } };
  console.log("coercion", a.at(index as any), b.join(separator as any));
}
detachDuringConversion(new Uint8Array(3), new Uint8Array(3));
detachDuringConversion(new Int16Array(3), new Int16Array(3));
