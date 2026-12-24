// The Uint8Array base64/hex methods check their arguments: the text must be a
// string, the options `undefined` or an object, and each option one of its
// names. The options are read in order, before the receiver's length.

function show(label: string, f: () => unknown): void {
  let out: string;
  try {
    const r: any = f();
    out = r instanceof Uint8Array ? "[" + Array.from(r).join() + "]" : JSON.stringify(r);
  } catch (e) {
    out = (e as any).name;
  }
  console.log(label, out);
}

const U: any = Uint8Array;
const notStrings: [string, any][] = [
  ["undefined", undefined], ["null", null], ["true", true], ["zero", 0], ["five", 5],
  ["negative", -1], ["fraction", 1.5], ["nan", NaN], ["tiny", JSON.parse("1e-312")],
  ["huge", 1e300], ["bigint", 10n], ["symbol", Symbol("a")], ["object", {}],
  ["toString", { toString: () => "00" }], ["array", ["00"]], ["function", () => 1],
  ["class", class A {}], ["date", new Date(0)], ["map", new Map()], ["bytes", new Uint8Array(2)],
  ["buffer", Buffer.from("00")], ["wrapped", Object("00")], ["proxy", new Proxy({}, {})],
];
for (const [name, v] of notStrings) {
  show("fromBase64 " + name, () => U.fromBase64(v));
  show("fromHex " + name, () => U.fromHex(v));
  show("setFromBase64 " + name, () => (new Uint8Array(4) as any).setFromBase64(v));
  show("setFromHex " + name, () => (new Uint8Array(4) as any).setFromHex(v));
  show("Buffer setFromHex " + name, () => (Buffer.alloc(4) as any).setFromHex(v));
}
show("no arguments", () => U.fromBase64());
show("no arguments", () => U.fromHex());
show("no arguments", () => (new Uint8Array(4) as any).setFromBase64());
show("no arguments", () => (new Uint8Array(4) as any).setFromHex());

// The same calls on a receiver and a constructor the compiler knows, and
// through a function value.
const known = new Uint8Array(4);
show("known", () => known.setFromHex(5 as any));
show("known", () => known.setFromBase64({} as any));
show("known", () => Uint8Array.fromHex(5 as any));
show("known", () => Uint8Array.fromBase64((() => 1) as any));
const { fromBase64, fromHex } = U;
const { setFromBase64, setFromHex } = U.prototype;
show("value", () => fromBase64(5));
show("value", () => fromHex({}));
show("value", () => setFromBase64.call(known, 5));
show("value", () => setFromHex.call(known, {}));
show("receiver", () => setFromHex.call(new Int8Array(4), 5));

// Options.
const withProps: any = () => 1;
withProps.alphabet = "base64url";
const optionBags: [string, any][] = [
  ["undefined", undefined], ["null", null], ["number", 5], ["string", "x"], ["true", true],
  ["bigint", 1n], ["symbol", Symbol("a")], ["empty", {}], ["array", []], ["function", withProps],
  ["proxy", new Proxy({ alphabet: "base64url" }, {})],
  ["inherited", Object.create({ alphabet: "base64url" })],
  ["alphabet undefined", { alphabet: undefined }], ["alphabet null", { alphabet: null }],
  ["alphabet number", { alphabet: 5 }], ["alphabet name", { alphabet: "base32" }],
  ["alphabet wrapped", { alphabet: Object("base64") }], ["alphabet case", { alphabet: "BASE64" }],
  ["last undefined", { lastChunkHandling: undefined }], ["last null", { lastChunkHandling: null }],
  ["last symbol", { lastChunkHandling: Symbol() }], ["last name", { lastChunkHandling: "lax" }],
  ["loose", { lastChunkHandling: "loose" }], ["strict", { lastChunkHandling: "strict" }],
  ["stop", { lastChunkHandling: "stop-before-partial" }], ["pad", { omitPadding: "yes" }],
];
for (const [name, o] of optionBags) {
  show("options fromBase64 " + name, () => U.fromBase64("AP8Q", o));
  show("options url " + name, () => U.fromBase64("-_-_", o));
  show("options partial " + name, () => U.fromBase64("AP8QAA", o));
  show("options setFromBase64 " + name, () => (new Uint8Array(4) as any).setFromBase64("AP8Q", o));
  show("options toBase64 " + name, () => (new Uint8Array([251, 255]) as any).toBase64(o));
}

// Order: receiver, text, options object, alphabet, lastChunkHandling, bytes.
const log: string[] = [];
const logged = (alphabet: any, last: any) => ({
  get lastChunkHandling() { log.push("last"); return last; },
  get alphabet() { log.push("alphabet"); return alphabet; },
  get omitPadding() { log.push("pad"); return last; },
});
const detachedView = () => {
  const b = new ArrayBuffer(4);
  const u = new Uint8Array(b);
  structuredClone(b, { transfer: [b] });
  return u;
};
const flush = () => { console.log("order", log.join() || "-"); log.length = 0; };
show("order", () => U.fromBase64(5, logged("base64", "loose"))); flush();
show("order", () => U.fromBase64("AP8Q", logged("bad", "loose"))); flush();
show("order", () => U.fromBase64("!", logged("base64", "bad"))); flush();
show("order", () => (known as any).setFromBase64("AP8Q", logged("base64", "loose"))); flush();
show("order", () => (known as any).toBase64(logged("base64", ""))); flush();
show("order", () => (detachedView() as any).setFromBase64("AP8Q", logged("base64", "loose"))); flush();
show("order", () => (detachedView() as any).toBase64(logged("base64", ""))); flush();
show("order", () => (known as any).setFromBase64("AP8Q", { get alphabet() { throw new RangeError("x"); } }));

// A getter that detaches, shrinks, grows or collects.
{
  const b = new ArrayBuffer(8);
  const u: any = new Uint8Array(b);
  const o = { get alphabet() { structuredClone(b, { transfer: [b] }); return "base64"; } };
  show("detach", () => u.setFromBase64("AP8QAP8Q", o));
  console.log("detach", u.length);
}
for (const size of [1, 5, 12]) {
  const b = new (ArrayBuffer as any)(8, { maxByteLength: 16 });
  const u: any = new Uint8Array(b);
  const o = { get lastChunkHandling() { b.resize(size); return "loose"; } };
  show("resize " + size, () => u.setFromBase64("AP8QAP8QAP8QAP8Q", o));
  console.log("resize", Array.from(u).join());
}
{
  const b = new (ArrayBuffer as any)(8, { maxByteLength: 16 });
  const u: any = new Uint8Array(b, 2, 4);
  show("out of bounds", () => u.setFromBase64("AP8Q", { get alphabet() { b.resize(3); return "base64"; } }));
}
{
  let kept: any[] = [];
  const collect = () => {
    for (let i = 0; i < 200000; i++) kept.push({ i, s: "k" + i });
    kept = [];
  };
  const long = "AP8Q".repeat(40 + (known.length & 1));
  const o = {
    get alphabet() { collect(); return "base" + 64; },
    get lastChunkHandling() { collect(); return ["stop", "before", "partial"].join("-"); },
  };
  const u: any = new Uint8Array(120);
  show("collect", () => u.setFromBase64(long.slice(0), o));
  console.log("collect", U.fromBase64(long.slice(0), o).toHex() === "00ff10".repeat(40), u.toHex() === "00ff10".repeat(40));
}

// Text longer than the receiver: an empty receiver takes nothing, and the
// length of a hex text is counted in code units.
for (const n of [0, 1, 2, 3]) {
  for (const s of ["zz", "zz!", "AP8!", "AP!!", "AP8Q!!", "00ff!!", "00ff10zz", "00\u00e9\u20ac", "\u00e9\u20ac", "\u00e9"]) {
    show(n + " " + JSON.stringify(s), () => (new Uint8Array(n) as any).setFromBase64(s));
    show(n + " " + JSON.stringify(s), () => (new Uint8Array(n) as any).setFromHex(s));
  }
}

// The result of the factories is a Uint8Array over its own exact buffer.
for (const r of [U.fromBase64("AP8Q"), U.fromHex("00ff10"), U.fromBase64("")]) {
  console.log(Object.prototype.toString.call(r), Buffer.isBuffer(r), r.constructor === Uint8Array, String(r), r.byteOffset, r.buffer.byteLength);
}

// Encoding names elsewhere: no other value is read as one.
const b4: any = Buffer.from("abcd");
for (const v of [{}, [1], () => 1, 5, null] as any[]) {
  show("isEncoding", () => Buffer.isEncoding(v));
  show("byteLength", () => Buffer.byteLength("abcd", v));
}
show("byteLength", () => [Buffer.byteLength("abcd", "hex"), Buffer.byteLength("abcd", "base64"), Buffer.byteLength("abcd", "utf16le")]);
