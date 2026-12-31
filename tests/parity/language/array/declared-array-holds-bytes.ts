// A binding declared as an array can hold an ArrayBuffer, a DataView or a
// Buffer. A method call runs that value's own method or throws a TypeError.
const values: Record<string, () => any> = {
  ArrayBuffer: () => new Uint8Array([3, 1, 2]).buffer,
  "empty ArrayBuffer": () => new ArrayBuffer(0),
  SharedArrayBuffer: () => new SharedArrayBuffer(4),
  DataView: () => new DataView(new ArrayBuffer(8)),
  Buffer: () => Buffer.from([3, 1, 2]),
  "long Buffer": () => Buffer.alloc(64, 7),
  Uint8Array: () => new Uint8Array([3, 1, 2]),
  Float64Array: () => new Float64Array([3, 1, 2]),
};
const bounds = [0, 2] as const;
const calls: Record<string, (v: any) => any> = {
  "slice(0, 1)": (v) => { function f(a: number[]) { return a.slice(0, 1); } return f(v); },
  "slice(1)": (v) => { function f(a: number[]) { return a.slice(1); } return f(v); },
  "slice(-2, -1)": (v) => { function f(a: number[]) { return a.slice(-2, -1); } return f(v); },
  "slice(...bounds)": (v) => { function f(a: number[]) { return a.slice(...bounds); } return f(v); },
  findLast: (v) => { function f(a: number[]) { return a.findLast((x) => x > 1); } return f(v); },
  "findLast, none": (v) => { function f(a: number[]) { return a.findLast((x) => x > 200); } return f(v); },
  findLastIndex: (v) => { function f(a: number[]) { return a.findLastIndex((x) => x > 1); } return f(v); },
  "findLastIndex, none": (v) => { function f(a: number[]) { return a.findLastIndex((x) => x > 200); } return f(v); },
  "sort(undefined)": (v) => { function f(a: number[]) { return a.sort(undefined); } return f(v); },
  "sort(comparator)": (v) => { function f(a: number[]) { return a.sort((x, y) => y - x); } return f(v); },
};
const show = (v: any): string => {
  if (typeof v !== "object" || v === null) return String(v);
  const bytes = ArrayBuffer.isView(v) ? new Uint8Array(v.buffer, v.byteOffset, v.byteLength) : new Uint8Array(v);
  return v.constructor.name + " " + Array.from(bytes).join();
};
for (const name of Object.keys(calls)) {
  for (const kind of Object.keys(values)) {
    const value = values[kind]();
    try {
      const result = calls[name](value);
      console.log(name, kind, show(result), result === value, show(value));
    } catch (e: any) {
      console.log(name, kind, e instanceof TypeError);
    }
  }
}
// An array method that such a value owns sees no elements.
const inherited: Record<string, (v: any) => any> = {
  every: (v) => { function f(a: number[]) { return a.every((x) => x > 0); } return f(v); },
  filter: (v) => { function f(a: number[]) { return a.filter((x) => x > 0); } return f(v); },
  find: (v) => { function f(a: number[]) { return a.find((x) => x > 0); } return f(v); },
  findIndex: (v) => { function f(a: number[]) { return a.findIndex((x) => x > 0); } return f(v); },
  findLast: (v) => { function f(a: number[]) { return a.findLast((x) => x > 0); } return f(v); },
  findLastIndex: (v) => { function f(a: number[]) { return a.findLastIndex((x) => x > 0); } return f(v); },
  forEach: (v) => { function f(a: number[]) { return a.forEach((x) => console.log("element", x)); } return f(v); },
  map: (v) => { function f(a: number[]) { return a.map((x) => x + 1); } return f(v); },
  some: (v) => { function f(a: number[]) { return a.some((x) => x > 0); } return f(v); },
  reduce: (v) => { function f(a: number[]) { return a.reduce((p, x) => p + x, 0); } return f(v); },
  reduceRight: (v) => { function f(a: number[]) { return a.reduceRight((p, x) => p + x, 0); } return f(v); },
};
for (const kind of ["ArrayBuffer", "SharedArrayBuffer", "DataView"]) {
  for (const name of Object.keys(inherited)) {
    const value = values[kind]();
    value[name] = (Array.prototype as any)[name];
    const result = inherited[name](value);
    console.log(kind, name, Array.isArray(result) ? result.length : result);
  }
}
