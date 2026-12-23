// `s.m?.(args)` on every kind of string receiver; the counter shows which arguments ran.
let n = 0; const e = () => { n++; return 1 };
const t = (l: string, f: () => any) => { try { console.log(l, f(), n) } catch (x: any) { console.log(l, "THREW", x.message, n) } };
const s: any = JSON.parse('"abc"'); const u: string = JSON.parse('"abc"');
t("lit", () => ("abc" as any).nope?.(e()));
t("typed", () => (u as any).nope?.(e()));
t("any", () => s.nope?.(e()));
t("anyq", () => s?.nope?.(e()));
t("typedq", () => (u as any)?.nope?.(e()));
t("toJSON", () => s.toJSON?.(e()));
t("then", () => s.then?.(e()));
t("symlit", () => ("abc" as any)[Symbol.asyncIterator]?.(e()));
t("symtyped", () => (u as any)[Symbol.asyncIterator]?.(e()));
t("iter", () => typeof s[Symbol.iterator]?.());
t("upper", () => s.toUpperCase?.());
t("plain", () => s.nope(e()));
const k: any = JSON.parse('"no"') + "pe"; t("key", () => s[k]?.(e())); t("keytyped", () => (u as any)[k]?.(e()));
const N: any = JSON.parse("5"); t("num", () => N.nope?.(e())); t("bool", () => (JSON.parse("true") as any).nope?.(e())); t("big", () => (BigInt(3) as any).nope?.(e())); t("sym", () => (Symbol("q") as any).nope?.(e()));
