// The WebAssembly functions take an ArrayBuffer or a typed array as their
// source; every other value is a TypeError that names the function.
const bytes = new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0]);
const kinds: [string, any][] = [
  ["undefined", undefined],
  ["null", null],
  ["true", true],
  ["integer", 5],
  ["1e300", 1e300],
  ["bigint", 5n],
  ["symbol", Symbol("s")],
  ["empty string", ""],
  ["long string", "a string that is longer than five"],
  ["object", {}],
  ["array", [0, 97, 115, 109]],
  ["function", () => 1],
  ["date", new Date(0)],
  ["data view", new DataView(bytes.buffer)],
  ["shared buffer", new SharedArrayBuffer(8)],
  ["Uint8Array", bytes],
  ["Buffer", Buffer.from(bytes)],
  ["ArrayBuffer", bytes.buffer],
  ["Uint16Array", new Uint16Array(bytes.buffer)],
  ["Float64Array", new Float64Array(bytes.buffer)],
  ["four bytes", bytes.slice(0, 4)],
];
const of = (e: any) => `${e.name} ${e.message.split(":").slice(0, 2).join(":")}`;
for (const [name, value] of kinds) {
  try {
    console.log(name, WebAssembly.validate(value));
  } catch (e) {
    console.log(name, of(e));
  }
  if (name === "four bytes") continue;
  try {
    console.log(name, new WebAssembly.Module(value) instanceof WebAssembly.Module);
  } catch (e) {
    console.log(name, of(e));
  }
  for (const f of [WebAssembly.compile, WebAssembly.instantiate] as any[]) {
    await f.call(WebAssembly, value).then(
      () => console.log(name, "resolved"),
      (e: any) => console.log(name, of(e)),
    );
  }
}
try {
  new WebAssembly.Instance({} as any);
} catch (e) {
  console.log(of(e));
}
