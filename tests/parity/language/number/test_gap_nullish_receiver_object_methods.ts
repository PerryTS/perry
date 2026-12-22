// Methods every value has, called on `undefined` and `null`: each throws the
// member read's TypeError, before an argument with a side effect runs.
const o: any[] = [];
let log = "";
function side(x: any): any { log += "S"; return x; }
function t(n: string, f: (v: any) => any) {
  for (const [k, v] of [["undef", undefined], ["null", null], ["big", 255n], ["num", 255], ["str", "16"], ["bool", true], ["obj", { a: 1 }], ["sym", Symbol("q")], ["date", [1, 2]]] as [string, any][]) {
    log = ""; let r; try { const x = f(v); r = typeof x + " " + (typeof x === "symbol" ? "sym" : typeof x === "object" ? "obj" : typeof x === "function" ? "fn" : String(x)); } catch (e) { r = (e as Error).name + " " + (e as Error).message; }
    o.push(n + " " + k + ": " + r + " " + log);
  }
}
t("ts16", (v) => v.toString(16)); t("ts", (v) => v.toString()); t("tsS", (v) => v.toString("16")); t("tsHex", (v) => v.toString("hex"));
t("tsSide", (v) => v.toString(side(16))); t("tsSideS", (v) => v.toString(String(side("16")))); t("ts99", (v) => v.toString(99));
t("opt", (v) => v?.toString(16)); t("vo", (v) => v.valueOf()); t("voSide", (v) => v.valueOf(side(1))); t("tls", (v) => typeof v.toLocaleString());
t("ipo", (v) => v.isPrototypeOf({})); t("lg", (v) => v.__lookupGetter__("a"));
t("comp", (v) => v["toString"](16)); t("comp2", (v) => { const k = side("toString"); return v[k](16); }); t("vopt", (v) => v?.valueOf());
t("throwArg", (v) => v.toString((() => { throw new RangeError("arg"); })()));
const sa: string[] = ["a"], ba: boolean[] = [true], na: number[] = [1], ma = new Map<string, bigint>([["a", 1n]]);
const g: [string, () => any][] = [["sa", () => sa[3].toString()], ["sa1", () => sa[0].toString()], ["sa16", () => (sa[3] as any).toString(16)], ["ba", () => ba[3].toString()], ["na", () => na[3].toString()], ["nav", () => na[3].valueOf()], ["sav", () => sa[3].valueOf()], ["sav0", () => sa[0].valueOf()], ["bav", () => ba[3].valueOf()], ["ma", () => ma.get("b")!.toString(16)], ["ma1", () => ma.get("a")!.toString(16)], ["naf", () => na[4].toFixed(2)], ["tl", () => sa[3].toLocaleString()], ["nap", () => na[4].toPrecision(2)], ["nae", () => na[4].toExponential(2)]];
for (const [n, f] of g) { let r; try { r = String(f()); } catch (e) { r = (e as Error).name + " " + (e as Error).message; } o.push(n + ": " + r); }
console.log(o.join("\n"));
