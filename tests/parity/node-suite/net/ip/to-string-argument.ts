import * as net from "node:net";

// The address tests convert their argument with ToString: an object's
// `toString`, `valueOf` (when `toString` is not callable) or
// `Symbol.toPrimitive` (hint "string") gives the text; a Symbol throws.
let calls = 0;
const v4 = { toString() { calls++; return "10.0.0.1"; } };
const v6 = { toString() { return "::1"; } };
const viaValueOf = { toString: undefined, valueOf() { return "127.0.0.1"; } };
const viaToPrimitive = {
  [Symbol.toPrimitive](hint: string) { return hint === "string" ? "fe80::1" : "x"; },
};
const withToJSON = { toJSON() { return "1.2.3.4"; } };

console.log("isIP", net.isIP(v4 as any), net.isIP(v6 as any), net.isIP(viaValueOf as any));
console.log("isIP toPrimitive", net.isIP(viaToPrimitive as any));
console.log("isIP toJSON ignored", net.isIP(withToJSON as any));
console.log("isIPv4", net.isIPv4(v4 as any), net.isIPv6(v6 as any), net.isIPv4(v6 as any));
console.log("toString called", calls > 0);
console.log("numbers", net.isIP(5 as any), net.isIP(undefined as any), net.isIP(null as any));
try {
  net.isIP(Symbol("s") as any);
  console.log("no throw");
} catch (e) {
  console.log("symbol", (e as Error).name);
}
const f: any = (net as any).isIP;
console.log("value form", f(v4), typeof f("x"));
