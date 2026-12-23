// A constructor static or a global function the program writes is called
// through the written value, as in node; calls the program never writes keep
// their builtin behavior. One case per holder family, plus aliases,
// defineProperty / Object.assign, `globalThis.X`, and a holder handed to code
// that writes it, and constant computed keys.
const out: string[] = [];
const say = (s: string) => out.push(s);
const tag = (name: string) => (...args: unknown[]) => name + "(" + args.join(",") + ")";

// Before the write the builtin runs.
say("canParse before: " + URL.canParse("https://a.example/"));

// Direct stores onto constructor statics.
(Buffer as any).allocUnsafe = tag("allocUnsafe");
say("Buffer.allocUnsafe: " + Buffer.allocUnsafe(4));
(ArrayBuffer as any).isView = tag("isView");
say("ArrayBuffer.isView: " + ArrayBuffer.isView(new Uint8Array(1)));
(AbortSignal as any).timeout = tag("timeout");
say("AbortSignal.timeout: " + AbortSignal.timeout(5));
(Proxy as any).revocable = tag("revocable");
say("Proxy.revocable: " + Proxy.revocable({}, {}));

// Through an alias of the constructor.
const U: any = URL;
U.canParse = tag("canParse");
say("URL.canParse: " + URL.canParse("x"));
const R: any = Response;
R.json = tag("json");
say("Response.json: " + Response.json(1));

// Inherited statics written on the subclass constructor.
const F: any = Float64Array;
F.of = tag("of");
say("Float64Array.of: " + Float64Array.of(1, 2));
say("Int8Array.of untouched: " + Int8Array.of(1, 2).join("|"));

// defineProperty / Object.assign onto the holder; `globalThis.X.m`.
Object.defineProperty(Iterator, "from", { value: tag("from"), writable: true, configurable: true });
say("Iterator.from: " + (Iterator as any).from([1]));
Object.assign(ReadableStream, { from: tag("rsfrom") });
say("ReadableStream.from: " + (ReadableStream as any).from([1]));
(globalThis as any).Uint8Array.fromHex = tag("fromHex");
say("Uint8Array.fromHex: " + (Uint8Array as any).fromHex("ff"));

// A holder handed to code that writes the member by name.
function patch(o: any, v: unknown) { o.escape = v; }
patch(RegExp, tag("escape"));
say("RegExp.escape: " + (RegExp as any).escape("a.b"));

// Computed keys whose value is a constant of the source.
const KEY = "concat";
(Buffer as any)[KEY] = tag("concat");
say("Buffer.concat: " + Buffer.concat([]));
(Buffer as any)["comp" + "are"] = tag("compare");
say("Buffer.compare: " + Buffer.compare(1 as any, 2 as any));
Object.defineProperty(URL, `create${"ObjectURL"}`, { value: tag("createObjectURL"), configurable: true, writable: true });
say("URL.createObjectURL: " + URL.createObjectURL(3 as any));

// A key chosen from several constants names each of them, wherever the choice
// stands; the member not chosen keeps its builtin behavior.
const yes = out.length > 0;
(Uint8Array as any)[yes ? "from" : "of"] = tag("u8from");
say("choice taken: " + Uint8Array.from([1]) + " " + Uint8Array.of(1, 2).length);
(Uint16Array as any)[yes ? "of" : "from"] = tag("u16of");
say("choice other: " + Uint16Array.of(1, 2) + " " + Uint16Array.from([1]).length);
const chosen = yes ? "from" : "of";
Object.defineProperty(Int16Array, chosen, { value: tag("i16from"), writable: true, configurable: true });
say("const choice, defineProperty: " + Int16Array.from([1]) + " " + Int16Array.of(1).length);
Reflect.set(Uint32Array, `${yes ? "fr" : "o"}om`, tag("u32from"));
say("template choice, Reflect.set: " + Uint32Array.from([1]));
(function () { [(Int32Array as any)[chosen]] = [tag("i32from")]; })();
say("choice, destructuring: " + Int32Array.from([1]));
delete (Number as any)[yes ? "isInteger" : "isFinite"];
say("choice, delete: " + typeof (Number as any).isInteger + " " + Number.isFinite(1));

// A constant key read inside a closure, and the stores of a borrowed method
// (`super.m = v` lands on `this`) and of an explicit receiver.
(() => {
  const inner = "isEncoding";
  const store = () => { (Buffer as any)[inner] = tag("isEncoding"); };
  store();
})();
say("closure key: " + Buffer.isEncoding("utf8"));
const lender: any = {
  one(v: unknown) { super.isBuffer = v; },
  choice(v: unknown) { super[yes ? "from" : "of"] = v; },
};
lender.one.call(Buffer, tag("isBuffer"));
say("super name: " + Buffer.isBuffer(1));
lender.choice.call(Float32Array, tag("f32from"));
say("super choice: " + Float32Array.from([1]) + " " + Float32Array.of(1, 2).length);
Reflect.set({}, "resolve", tag("resolve"), Promise);
say("explicit receiver: " + Promise.resolve(1));
(crypto as any).randomUUID = tag("randomUUID");
say("crypto.randomUUID: " + crypto.randomUUID());
(performance as any).now = tag("now");
say("performance.now: " + performance.now());

// Global functions written through an alias of the global object.
const G: any = globalThis;
G.parseInt = tag("parseInt");
say("parseInt: " + parseInt("12", 10));
G.isNaN = tag("isNaN");
say("isNaN: " + isNaN(1));
G.encodeURIComponent = function (this: unknown, s: string) { return "enc(" + s + ") this=" + typeof this; };
say("encodeURIComponent: " + encodeURIComponent("a b"));
say("globalThis.isNaN: " + globalThis.isNaN(2));

// Unwritten members and functions keep their builtin behavior.
say("Buffer.byteLength: " + Buffer.byteLength("abc"));
say("parseFloat: " + parseFloat("1.5"));
say("decodeURI: " + decodeURI("a%20b"));

console.log(out.join("\n"));
