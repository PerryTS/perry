// performance.mark and PerformanceMark refuse options that are no object.
import { performance as perf } from "node:perf_hooks";
const run = (name: string, f: () => any) => {
  try { const v = f(); console.log(name, "ok", v === undefined ? "" : v); } catch (e: any) { console.log(name, e.name, e.code, e.message.split("\n")[0]); }
};
const values: [string, any][] = [["undefined", undefined], ["null", null], ["5", 5], ["'abc'", "abc"], ["true", true], ["{}", {}], ["fn", () => 1], ["[]", []], ["sym", Symbol("s")], ["big", 1n], ["set", new Set(["a", "b"])], ["u8", new Uint8Array([65, 66])], ["String", new String("ab")]];
for (const [n, v] of values) run(`mark("a", ${n})`, () => perf.mark("a", v).name);
for (const [n, v] of values) run(`PerformanceMark(${n})`, () => new PerformanceMark("a", v).name);
