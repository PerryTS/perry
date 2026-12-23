// A store whose key only exists at run time may not replace a built-in static
// or global function the program calls directly: perry throws a TypeError
// before the store. A member no direct call names is replaced as in node. With
// --allow-computed-builtin-writes the store happens and is used, as in node.
// Adding members, program functions and the same value are always allowed.
const out: string[] = [];
const say = (s: string) => out.push(s);
const attempt = (name: string, f: () => void, read: () => unknown) => {
  let how = "stored";
  try { f(); } catch (e) { how = (e as Error).name; }
  say(name + ": " + how + " " + read());
};
const key = (s: string) => s.split("").reverse().join("");
const tag = (name: string) => (...args: unknown[]) => name + "(" + args.length + ")";
function put(o: any, k: any, v: unknown) { o[k] = v; }

// Calls of members that are only read below: each is a direct call.
function direct(x: any): unknown {
  return [AbortSignal.timeout(x), Response.json(x), Buffer.byteLength(x), Buffer.concat(x), Buffer.compare(x, x),
    parseFloat(x), isNaN(x), isFinite(x), decodeURI(x), URL.revokeObjectURL(x)];
}
if (out.length > 0) direct(1);

attempt("o[k]", () => put(Buffer, key("gnidocnEsi"), tag("isEncoding")), () => Buffer.isEncoding("utf8"));
attempt("inlined constant", () => put(RegExp, "escape", tag("escape")), () => (RegExp as any).escape("a"));
attempt("known holder", () => { (URL as any)[key("esraPnac")] = tag("canParse"); }, () => URL.canParse("x"));
attempt("inherited static", () => put(Float64Array, key("fo"), tag("of")), () => Float64Array.of(1).length);
attempt("key object", () => put(ArrayBuffer, { toString: () => key("weiVsi") }, tag("isView")), () => ArrayBuffer.isView(1));
attempt("assign", () => { Object.assign(AbortSignal, JSON.parse('{"timeout":1}')); }, () => typeof AbortSignal.timeout);
attempt("defineProperty", () => { Object.defineProperty(Response, key("nosj"), { value: tag("json"), configurable: true, writable: true }); }, () => typeof (Response as any).json(1));
const define = Object.defineProperty;
attempt("defineProperty value", () => { define(Proxy, key("elbacover"), { value: tag("revocable"), configurable: true, writable: true }); }, () => typeof Proxy.revocable({}, {}));
attempt("Reflect.set", () => { Reflect.set(Uint8Array, key("xeHmorf"), tag("fromHex")); }, () => typeof Uint8Array.fromHex("ff"));
// Through a cast the call reads the property: the store is made and used.
attempt("Reflect.set, read", () => { Reflect.set(Uint8Array, key("46esaBmorf"), tag("fromBase64")); }, () => typeof (Uint8Array as any).fromBase64("AA=="));
attempt("delete", () => { delete (Buffer as any)[key("htgneLetyb")]; }, () => typeof (Buffer as any).byteLength);
attempt("global", () => put(globalThis, key("tnIesrap"), tag("parseInt")), () => parseInt("7"));
attempt("global number", () => put(globalThis, key("taolFesrap"), 1), () => typeof parseFloat);
attempt("global update", () => { (globalThis as any)[key("NaNsi")]++; }, () => typeof isNaN);
attempt("global assign", () => { Object.assign(globalThis, JSON.parse('{"isFinite":1}')); }, () => typeof isFinite);
attempt("global defineProperty", () => { Object.defineProperty(globalThis, key("IRUedocne"), { value: tag("encodeURI"), configurable: true, writable: true }); }, () => encodeURI("a b"));
attempt("global delete", () => { delete (globalThis as any)[key("IRUedoced")]; }, () => typeof decodeURI);

// Every other form that stores under a run-time key.
attempt("update", () => { (Buffer as any)[key("tacnoc")]++; }, () => typeof Buffer.concat);
attempt("compound", () => { (Buffer as any)[key("erapmoc")] += "x"; }, () => typeof Buffer.compare);
attempt("logical and", () => { (Buffer as any)[key("reffuBsi")] &&= tag("isBuffer"); }, () => Buffer.isBuffer(1));
attempt("logical or keeps", () => { (Array as any)[key("yarrAsi")] ||= tag("isArray"); }, () => Array.isArray([]));
attempt("nullish keeps", () => { (Number as any)[key("regetnIsi")] ??= tag("isInteger"); }, () => Number.isInteger(1));
attempt("array pattern", () => { [(Date as any)[key("won")]] = [tag("now")]; }, () => typeof Date.now());
attempt("object pattern", () => { ({ v: (Number as any)[key("etiniFsi")] } = { v: tag("isFinite") } as any); }, () => Number.isFinite(1));
attempt("for-of target", () => { for ((String as any)[key("edoCrahCmorf")] of [tag("fromCharCode")]) { } }, () => String.fromCharCode(65));
attempt("Reflect.defineProperty", () => { Reflect.defineProperty(Promise, key("evloser"), { value: tag("resolve"), configurable: true, writable: true }); }, () => typeof Promise.resolve(1));
attempt("assign proxy", () => { Object.assign(Symbol, new Proxy({ for: tag("for") }, {})); }, () => typeof Symbol.for("a"));
attempt("assign getter", () => { Object.assign(Number, { get isSafeInteger() { return tag("isSafeInteger"); } }); }, () => Number.isSafeInteger(1));
attempt("assign spread", () => { Object.assign(Map, { ...JSON.parse('{"groupBy":1}') }); }, () => typeof Map.groupBy);
attempt("defineProperties proxy", () => { Object.defineProperties(BigInt, new Proxy({ asIntN: { value: tag("asIntN") } }, {})); }, () => BigInt.asIntN(8, 1n));
attempt("partly unknown choice", () => { (Date as any)[out.length ? key("esrap") : "UTC"] = tag("parse"); }, () => typeof Date.parse("x"));

// The store of a borrowed method lands on `this`, that of `Reflect.set` on its
// receiver.
const lender: any = { put(k: any, v: unknown) { super[k] = v; } };
class Base {}
class Lender extends Base { static put(k: any, v: unknown) { super[k] = v; } }
attempt("super", () => lender.put.call(Uint8Array, key("morf"), tag("from")), () => typeof Uint8Array.from([1]));
attempt("super key object", () => lender.put.call(Uint8Array, { toString: () => key("fo") }, tag("of")), () => typeof Uint8Array.of(1));
attempt("static super", () => (Lender.put as any).call(URL, key("LRUtcejbOekover"), tag("revokeObjectURL")), () => typeof URL.revokeObjectURL("blob:x"));
attempt("receiver", () => { Reflect.set({}, key("CTU"), tag("UTC"), Date); }, () => typeof Date.UTC(2020));

// Members a namespace object inherits from its interface. The calls of
// `performance` read the property, so its store is made and used.
attempt("crypto", () => put(crypto, key("DIUUmodnar"), tag("randomUUID")), () => crypto.randomUUID().length);
attempt("crypto known", () => { (crypto as any)[key("seulaVmodnaRteg")] = tag("getRandomValues"); }, () => crypto.getRandomValues(new Uint8Array(3)).length);
attempt("crypto.subtle", () => put(crypto.subtle, key("tsegid"), tag("digest")), () => typeof crypto.subtle.digest("SHA-256", new Uint8Array(1)));
attempt("crypto new member", () => put(crypto, key("artxe"), 3), () => (crypto as any).extra);
attempt("performance", () => put(performance, key("won"), tag("now")), () => performance.now());

// No direct call: a static the program only reads, a constructor on the global.
attempt("static not called", () => put(Buffer, key("morFsetyBypoc"), tag("copyBytesFrom")), () => (Buffer as any).copyBytesFrom === undefined);
const RealEventTarget = EventTarget;
attempt("global constructor", () => put(globalThis, key("tegraTtnevE"), tag("EventTarget")), () => (globalThis as any).EventTarget === RealEventTarget);

// Always allowed.
attempt("new member", () => put(Buffer, key("artxe"), 1), () => (Buffer as any).extra);
attempt("new global", () => put(globalThis, key("artxe"), 2), () => (globalThis as any).extra);
attempt("same value", () => put(Buffer, key("colla"), Buffer.alloc), () => Buffer.alloc(2).length);
class Own { static from() { return "own"; } }
attempt("program class", () => put(Own, key("morf"), tag("ownFrom")), () => Own.from());
const table: any = {};
attempt("program object", () => put(table, key("morf"), tag("tableFrom")), () => table.from());

console.log(out.join("\n"));
