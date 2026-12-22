// A string fill checks its encoding before its range; other fills ignore it.
import { Buffer } from "node:buffer";

function attempt(label: string, run: () => unknown): void {
  try {
    console.log(label, run());
  } catch (error: any) {
    console.log(label, "threw", error.name, error.code, error.message);
  }
}

const fills: any[][] = [
  ["zz", 0, 4, 5], ["zz", 0, 4, {}], ["zz", 0, 4, true], ["zz", 0, 4, null], ["zz", 0, 4, undefined],
  ["zz", 0, 4, ""], ["zz", 0, 4, "nope"], ["7a", 0, 4, "hex"], ["zz", "nope"], ["zz", 0, "nope"],
  ["7a", 0, "hex"], ["zz", 4, 0, 5], ["", 0, 4, 5], ["zz", 9, 10, 5], ["zz", 0, 0, 5],
  ["7a", undefined, undefined, "hex"], ["zz", undefined, undefined, 5], [1, 0, 4, 5], [Buffer.from("a"), 0, 4, 5],
];
for (const args of fills) {
  attempt("fill " + JSON.stringify(args), () => (Buffer.alloc(4) as any).fill(...args).toString("hex"));
}
for (const args of [["zz", 5], ["zz", 0], ["zz", false], ["zz", null], ["zz", undefined], ["", 5], ["7a", "hex"], [1, 5]] as any[][]) {
  attempt("alloc " + JSON.stringify(args), () => (Buffer as any).alloc(4, ...args).toString("hex"));
}
attempt("alloc unknown", () => Buffer.alloc(4, "zz", "nope" as any));
attempt("alloc number", () => Buffer.alloc(4, "zz", 5 as any));
