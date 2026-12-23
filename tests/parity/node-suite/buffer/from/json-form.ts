// Buffer.from reads the JSON form of a Buffer back, after the rules for `length`.
const show = (name: string, make: () => any) => {
  try { const b = make(); console.log(name, Buffer.isBuffer(b), b); }
  catch (e: any) { console.log(name, e.name, e.code, e.message); }
};
const B: any = Buffer;
show("json", () => B.from(JSON.parse(JSON.stringify(Buffer.from([1, 2])))));
show("literal", () => B.from({ type: "Buffer", data: [3, 4] }));
show("coerce", () => B.from({ type: "Buffer", data: [257, -1, "7", 1.9, null, NaN] }));
show("empty", () => B.from({ type: "Buffer", data: [] }));
show("length wins", () => B.from({ type: "Buffer", data: [3, 4], length: 1, 0: 9 }));
show("other type", () => B.from({ type: "Other", data: [3, 4] }));
show("no array", () => B.from({ type: "Buffer", data: { length: 1, 0: 5 } }));
show("typed data", () => B.from({ type: "Buffer", data: new Uint8Array([1]) }));
show("string data", () => B.from({ type: "Buffer", data: "ab" }));
show("no data", () => B.from({ type: "Buffer" }));
show("data only", () => B.from({ data: [1] }));
show("getter", () => B.from({ get type() { return "Buf" + "fer"; }, get data() { return [8]; } }));
class J { type = "Buffer"; data = [6]; }
show("class", () => B.from(new J()));
show("inherited", () => B.from(Object.create({ type: "Buffer", data: [5] })));
show("null proto", () => B.from(Object.assign(Object.create(null), { type: "Buffer", data: [4] })));
show("json over toPrimitive", () => B.from({ type: "Buffer", data: [2], [Symbol.toPrimitive]: () => "x" }));
show("valueOf json", () => B.from({ valueOf() { return { type: "Buffer", data: [1] }; } }));
show("json hex", () => B.from({ type: "Buffer", data: [1] }, "hex"));
show("holes", () => B.from({ type: "Buffer", data: [1, , 3] }));
show("throws getter", () => B.from({ get type() { throw new RangeError("boom"); } }));
show("nested proxy", () => B.from({ type: "Buffer", data: new Proxy([1, 2], {}) }));
for (const length of [2, "2", null, NaN, -1, 1.9, true, 0, {}]) show("length " + String(length), () => B.from({ length, 0: 7, 1: 8, 2: 9 }));
show("length undefined", () => B.from({ length: undefined, 0: 7 }));
show("empty object", () => B.from({}));
show("function", () => B.from(() => 1));
show("function2", () => B.from(function (a: any) {}));
show("class", () => B.from(class A {}));
show("map", () => B.from(new Map([[1, 2]])));
show("set", () => B.from(new Set([1])));
show("regexp", () => B.from(/a/));
show("error", () => B.from(new Error("x")));
show("promise", () => B.from(Promise.resolve(1)));
show("dataview", () => B.from(new DataView(new ArrayBuffer(2))));
show("buffer prop", () => B.from({ buffer: new ArrayBuffer(3) }));
show("String", () => B.from(new String("hey")));
show("Number", () => B.from(new Number(3)));
show("u16", () => B.from(new Uint16Array([1, 256, 3])));
show("f32", () => B.from(new Float32Array([1.5, 300])));
show("array", () => B.from([1, "2", 300]));
show("toPrimitive", () => B.from({ [Symbol.toPrimitive]: () => "p" }));
show("toPrimitive num", () => B.from({ [Symbol.toPrimitive]: () => 1 }));
show("null", () => B.from(null)); show("num", () => B.from(1)); show("sym", () => B.from(Symbol("a")));
show("arguments", () => (function (..._a: any[]) { return B.from(arguments); })(1, 2));
