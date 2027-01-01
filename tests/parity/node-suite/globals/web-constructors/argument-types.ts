// Blob, File and the web streams refuse an argument of another type.
const run = (name: string, f: () => any) => {
  try { const v = f(); console.log(name, "ok", v === undefined ? "" : v); } catch (e: any) { console.log(name, e.name, e.code, e.message.split("\n")[0]); }
};
const values: [string, any][] = [["undefined", undefined], ["null", null], ["5", 5], ["'abc'", "abc"], ["true", true], ["{}", {}], ["fn", () => 1], ["[]", []], ["sym", Symbol("s")], ["big", 1n], ["set", new Set(["a", "b"])], ["u8", new Uint8Array([65, 66])], ["String", new String("ab")]];
for (const [n, v] of values) run(`Blob(${n})`, () => new Blob(v).size);
for (const [n, v] of values) run(`Blob([], ${n})`, () => new Blob([], v).type);
for (const [n, v] of values) run(`File(${n})`, () => new File(v, "a").size);
for (const [n, v] of values) run(`File([], "a", ${n})`, () => new File([], "a", v).type);
run("Blob()", () => new Blob().size);
const B = Blob as any;
run("dyn Blob", () => new B("abc"));
run("iter", () => new Blob({ *[Symbol.iterator]() { yield "a"; yield "bc"; } } as any).size);
const streams: [string, any][] = [["Readable", ReadableStream], ["Writable", WritableStream], ["Transform", TransformStream]];
for (const [s, C] of streams) {
  for (const [n, v] of values) run(`${s}(${n})`, () => typeof new C(v));
  for (const [n, v] of values) run(`${s}(undefined, ${n})`, () => typeof new C(undefined, v));
}
for (const [n, v] of values) run(`Transform(u, u, ${n})`, () => typeof new TransformStream(undefined, undefined, v));
for (const [n, v] of values) run(`static Readable(${n})`, () => typeof new ReadableStream(v));
for (const [n, v] of values) run(`static Writable(${n})`, () => typeof new WritableStream(v));
run("static Writable(null)", () => new WritableStream(null as any));
class Sub extends WritableStream {}
run("subclass", () => typeof new Sub());
run("subclass 5", () => new Sub(5 as any));
run("default marks", () => [new WritableStream().getWriter().desiredSize, new TransformStream().writable.getWriter().desiredSize].join());
