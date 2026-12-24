// toSpliced, with, at and sort read the length and the elements of the array when Node does.
const show = (n: string, f: () => any) => { let r: string; try { const v = f(); r = typeof v === "string" ? v : v === undefined ? "undefined" : JSON.stringify(v, (_k, x) => (x === undefined ? "undefined" : x)); } catch (e: any) { r = e.name + ": " + e.message; } console.log(n + ":", r.length > 300 ? r.slice(0, 200) + "#" + r.length : r); };
const keys = (a: any[]) => a.length + " " + Object.keys(a).length + " " + a.map((x) => (x === undefined ? "u" : typeof x === "object" && x ? "o" + x.i : String(x))).join(" ");
const changes: Record<string, (a: any[]) => void> = {
  nothing: () => {}, shorter: (a) => { a.length = 3; }, "length 0": (a) => { a.length = 0; }, shift: (a) => { a.shift(); a.shift(); },
  splice: (a) => { a.splice(1, 4, "s"); }, store: (a) => { a[0] = "first"; a[5] = { i: 55 }; a[a.length - 1] = "last"; }, delete: (a) => { delete a[1]; delete a[6]; }, reverse: (a) => { a.reverse(); }, 
  getter: (a) => { Object.defineProperty(a, 4, { get: () => "read", configurable: true, enumerable: true }); }, "own prototype": (a) => { a.length = 5; delete a[1]; Object.setPrototypeOf(a, Object.create(Array.prototype, { 1: { value: "inherited 1" }, 7: { value: "inherited 7" } })); }, freeze: (a) => { Object.freeze(a); },
};
const contents: Record<string, () => any[]> = { ints: () => [9, 1, 8, 2, 7, 3, 6, 4], doubles: () => [0.5, 9.5, 1.5, 8.5, 2.5, 7.5, 3.5, 6.5], strings: () => ["h", "a longer text", "g", "b", "f", "c", "e", "d"], objects: () => [3, 1, 2, 0, 5, 4, 7, 6].map((i) => ({ i, toString: () => "k" + i })), "with holes": () => [1, , "x", undefined, , 6, null, 8] };
const by = (a: any[], c: (a: any[]) => void, v: any) => { let n = 0; return { valueOf() { if (!n++) c(a); return v; } } as any; };
for (const [c, change] of Object.entries(changes)) for (const [k, make] of Object.entries(contents)) {
  const run = (n: string, f: (a: any[]) => any) => show(c + ", " + k + ", " + n, () => { const a = make(); const r = f(a); return (Array.isArray(r) ? keys(r) : String(r)) + " | " + (a.length > 200 ? a.length : keys(a)); });
  run("toSpliced start", (a) => a.toSpliced(by(a, change, 1), 2, "in")); run("toSpliced count", (a) => a.toSpliced(-3, by(a, change, 1), "in", "in 2")); run("toSpliced, all", (a) => a.toSpliced(by(a, change, 8), 0)); run("toSpliced, none left", (a) => a.toSpliced(0, by(a, change, 99)));
  run("with", (a) => a.with(by(a, change, 1), "new")); run("with, last", (a) => a.with(by(a, change, -1), "new")); run("with, past the end", (a) => { try { return a.with(by(a, change, 8), "new"); } catch (e: any) { return e.name; } });
  run("at 0", (a) => a.at(by(a, change, 0))); run("at 6", (a) => a.at(by(a, change, 6))); run("at -1", (a) => a.at(by(a, change, -1))); run("at -8", (a) => a.at(by(a, change, -8))); run("at 9", (a) => a.at(by(a, change, 9)));
  if (/^(nothing|store|delete|reverse)$/.test(c)) for (const at of [0, 3, 7]) {
    const put = (a: any[]) => { let n = 0; a[at] = { i: "s", toString() { if (!n++) change(a); return "bb"; } }; return a; };
    run("sort " + at, (a) => put(a).sort()); run("sort undefined " + at, (a) => put(a).sort(undefined)); run("toSorted " + at, (a) => put(a).toSorted());
  }
}
// A hole is read as undefined by the methods that return a copy.
for (const a of [[, 1], [1, , 3], [1, 2, ,], [, ,], new Array(3)] as any[][]) show("holes", () => [a.toReversed(), a.toSpliced(0, 0), a.toSpliced(1, 1, "x"), a.toSpliced(-1, 0, "y"), a.with(0, "w"), a.toSorted()].map((r) => r.length + ":" + Object.keys(r).join("") + ":" + r.map((x) => (x === undefined ? "u" : x)).join("")).join(" "));
// A sort that throws leaves the array as it was.
show("sort throws", () => { const a: any[] = [3, { toString() { throw new RangeError("own"); } }, 1]; try { a.sort(); } catch (e: any) { return e.message + " " + a.length + " " + a[0] + a[2]; } });
export {};
