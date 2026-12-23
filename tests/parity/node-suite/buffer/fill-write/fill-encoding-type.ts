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

// An empty buffer needs no fill, so its encoding is not read.
attempt("alloc empty", () => Buffer.alloc(0, "zz", 5 as any).length);
attempt("alloc empty", () => Buffer.alloc(0, "zz", "nope" as any).length);
attempt("alloc String object", () => Buffer.alloc(4, "7a", new String("hex") as any).toString("hex"));
attempt("alloc String object", () => Buffer.alloc(4, "7a", new String("nope") as any));

// The size is checked after every argument is evaluated.
const read: string[] = [];
const next = (name: string, value: any): any => (read.push(name), value);
attempt("alloc order", () => Buffer.alloc(next("size", "x"), next("fill", "zz"), next("encoding", 5)));
console.log(read.join());

const alloc: any = Buffer.alloc;
attempt("alloc captured", () => alloc(4, "zz", 5));
attempt("alloc captured", () => alloc(4, "7a", "hex").toString("hex"));
for (const size of ["4", NaN, -1, 4.9, undefined] as any[]) {
  attempt("alloc captured size " + size, () => alloc(size).length);
  attempt("alloc captured size and fill " + size, () => alloc(size, "a").toString("hex"));
}

// An encoding that is not a string is known by its length and its text.
const named = (length: any, text: string): any => ({
  get length() { read.push("length"); return length; },
  toString() { read.push("text"); return text; },
});
for (const [length, text] of [[3, "hex"], [3, "HeX"], [4, "hex"], ["3", "hex"], [6, "latin1"], [8, "UTF-16le"], [3, "abc"], [0, ""]] as [any, string][]) {
  for (const value of ["7a", "é", "€", ""]) {
    read.length = 0;
    attempt(`named ${length} ${text} ${value}`, () => Buffer.alloc(4).fill(value, 0, 4, named(length, text)).toString("hex"));
    attempt(`named alloc ${length} ${text} ${value}`, () => Buffer.alloc(4, value, named(length, text)).toString("hex"));
    console.log(read.join());
  }
}

// The range is checked after the encoding.
const bounds: any[] = [undefined, null, -1, -0, 0, 1.5, 2, 4, 5, 2 ** 40, 2 ** 53, NaN, Infinity, "1", {}, true];
for (const value of ["a", 1, Buffer.from("ab")]) {
  for (const offset of bounds) {
    for (const end of bounds) {
      attempt(`range ${value} ${String(offset)} ${String(end)}`, () => (Buffer.alloc(4) as any).fill(value, offset, end).toString("hex"));
    }
  }
}
attempt("range and encoding", () => (Buffer.alloc(4) as any).fill("a", -1, 9, "nope"));

for (const value of ["zz", "z'z", "z\nz", "z".repeat(130), Buffer.alloc(0), new Uint16Array(0)] as any[]) {
  attempt("invalid value", () => Buffer.alloc(4).fill(value, "hex" as any));
  attempt("invalid value", () => Buffer.alloc(4, value, "hex"));
}
