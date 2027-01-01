// createInterface refuses an argument that names no input stream.
import readline from "node:readline";
import rlp from "node:readline/promises";
import { PassThrough } from "node:stream";
const run = (name: string, f: () => any) => {
  try { const v = f(); console.log(name, "ok", v === undefined ? "" : v); } catch (e: any) { console.log(name, e.name, e.code, e.message.split("\n")[0]); }
};
const values: [string, any][] = [["undefined", undefined], ["null", null], ["5", 5], ["'abc'", "abc"], ["true", true], ["{}", {}], ["fn", () => 1], ["[]", []], ["sym", Symbol("s")], ["big", 1n], ["set", new Set(["a", "b"])], ["u8", new Uint8Array([65, 66])], ["String", new String("ab")]];
for (const [n, v] of values) if (n !== "undefined") run(`createInterface(${n})`, () => { const r = readline.createInterface(v); r.close(); return typeof r; });
run("createInterface()", () => (readline as any).createInterface());
run("promises.createInterface(5)", () => (rlp as any).createInterface(5));
run("Interface(5)", () => new (readline as any).Interface(5));
run("input 5", () => readline.createInterface({ input: 5 } as any));
run("input {}", () => readline.createInterface({ input: {} } as any));
const r = readline.createInterface({ input: new PassThrough() }); r.close(); console.log("input stream ok");
