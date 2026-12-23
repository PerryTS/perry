// Uint8Array base64/hex: the text is a String or a TypeError; options are undefined or an Object; each option is read once, in order, and never converted.
const out: string[] = [];
const t = (n: string, f: any) => { let r; try { r = f(); r = "= " + (r instanceof Uint8Array ? "u8 " + Array.from(r).join() : typeof r === "object" ? JSON.stringify(r) : String(r)); } catch (e: any) { r = e.name + (e instanceof TypeError || e instanceof SyntaxError ? "" : "?" + e.message); } console.log(n, "[" + out.splice(0).join() + "]", r); };
const U: any = Uint8Array; const u = (): any => new Uint8Array([251, 255, 191, 1]);
const bad: any[] = [["undefined", undefined], ["null", null], ["number", 5], ["bigint", 7n], ["true", true], ["object", {}], ["array", ["AA=="]], ["symbol", Symbol.iterator], ["String object", new String("AA==")], ["toString object", { toString() { out.push("toString"); return "base64"; } }]];
for (const [n, v] of bad) {
  t("fromBase64 " + n, () => U.fromBase64(v)); t("setFromBase64 " + n, () => u().setFromBase64(v)); t("fromHex " + n, () => U.fromHex(v)); t("setFromHex " + n, () => u().setFromHex(v));
  t("alphabet to " + n, () => u().toBase64({ alphabet: v })); t("alphabet from " + n, () => U.fromBase64("AA==", { alphabet: v })); t("alphabet set " + n, () => u().setFromBase64("AA==", { alphabet: v }));
  t("last from " + n, () => U.fromBase64("AA==", { lastChunkHandling: v })); t("last set " + n, () => u().setFromBase64("AA==", { lastChunkHandling: v }));
  t("omitPadding " + n, () => u().toBase64({ omitPadding: v }));
  t("options to " + n, () => u().toBase64(v)); t("options from " + n, () => U.fromBase64("AA==", v)); t("options set " + n, () => u().setFromBase64("AA==", v));
}
t("no arguments", () => U.fromBase64()); t("no arguments hex", () => U.fromHex()); t("no arguments set", () => u().setFromHex()); t("no arguments set64", () => u().setFromBase64());
for (const a of ["base64", "base64url", "BASE64", "", "base64\0"]) { t("alphabet " + JSON.stringify(a), () => u().toBase64({ alphabet: a })); t("alphabet from " + JSON.stringify(a), () => U.fromBase64("-_-_", { alphabet: a })); }
for (const l of ["loose", "strict", "stop-before-partial", "x"]) { t("last " + l, () => U.fromBase64("AAA", { lastChunkHandling: l })); t("last set " + l, () => u().setFromBase64("AAAAAA", { lastChunkHandling: l })); }
const opts = (al: any, la: any, om: any): any => ({ get alphabet() { out.push("alphabet"); return al; }, get lastChunkHandling() { out.push("last"); return la; }, get omitPadding() { out.push("omit"); return om; } });
t("getters to", () => u().toBase64(opts("base64url", "loose", true))); t("getters from", () => U.fromBase64("AA==", opts("base64", "strict", 0))); t("getters set", () => u().setFromBase64("AA==", opts("base64", "strict", 0)));
t("getters bad alphabet to", () => u().toBase64(opts(5, 5, 0))); t("getters bad alphabet from", () => U.fromBase64("AA==", opts(5, 5, 0))); t("getters bad last", () => U.fromBase64("AA==", opts(undefined, 5, 0)));
t("bad input before options", () => U.fromBase64(5, opts("base64", "loose", 0))); t("bad input before options set", () => u().setFromBase64(5, opts("base64", "loose", 0)));
const thr: any = { get alphabet() { out.push("alphabet"); throw new RangeError("mine"); } }; t("getter throws to", () => u().toBase64(thr)); t("getter throws from", () => U.fromBase64("AA==", thr)); t("getter throws set", () => u().setFromBase64("AA==", thr));
const px: any = new Proxy({}, { get(_t, k) { out.push(String(k)); return undefined; } }); t("proxy to", () => u().toBase64(px)); t("proxy from", () => U.fromBase64("AA==", px)); t("proxy set", () => u().setFromBase64("AA==", px));
t("inherited options", () => u().toBase64(Object.create({ alphabet: "base64url", omitPadding: 1 }))); t("function options", () => u().toBase64(Object.assign(() => 1, { alphabet: "base64url" }))); t("array options", () => u().toBase64([]));
const P: any = Uint8Array.prototype;
for (const [n, r] of [["undefined", undefined], ["object", {}], ["Int8Array", new Int8Array(2)], ["array", [1]], ["string", "ab"], ["Uint8ClampedArray", new Uint8ClampedArray(2)]] as any[]) { t("receiver toBase64 " + n, () => P.toBase64.call(r)); t("receiver toHex " + n, () => P.toHex.call(r)); t("receiver setFromHex " + n, () => P.setFromHex.call(r, "00")); t("receiver setFromBase64 " + n, () => P.setFromBase64.call(r, "AA==")); t("receiver toBase64 opts " + n, () => P.toBase64.call(r, opts("base64", "loose", 0))); }
t("extracted fromBase64", () => { const g = U.fromBase64; return g("AA=="); }); t("extracted fromHex bad", () => { const g = U.fromHex; return g(5); });
t("buffer toHex", () => (Buffer.from([1, 2]) as any).toHex()); t("buffer setFromHex bad", () => (Buffer.from([1, 2]) as any).setFromHex(5)); t("buffer toBase64 bad", () => (Buffer.from([1, 2]) as any).toBase64({ alphabet: 5 }));
t("hex odd", () => U.fromHex("abc")); t("hex bad", () => U.fromHex("zz")); t("hex short", () => U.fromHex("ab")); t("hex upper", () => U.fromHex("ABCDEF")); t("hex set", () => u().setFromHex("aabbccddeeff")); t("hex set odd", () => u().setFromHex("aab"));
const long = U.fromHex("00".repeat(3) + "ff"); t("toHex", () => long.toHex()); t("typed direct", () => new Uint8Array([1]).toBase64({ alphabet: 5 as any }));
t("ws base64", () => U.fromBase64(" A A = = ")); t("set partial write", () => { const x = u(); try { x.setFromBase64("AAAA!"); } catch (e) { out.push((e as any).name); } return x; });
const detached = u(); structuredClone(detached.buffer, { transfer: [detached.buffer] }); t("detached toBase64", () => detached.toBase64(opts("base64", "loose", 0))); t("detached toHex", () => detached.toHex()); t("detached setFromHex", () => detached.setFromHex("00")); t("detached setFromBase64", () => detached.setFromBase64("AA==", opts("base64", "loose", 0)));
