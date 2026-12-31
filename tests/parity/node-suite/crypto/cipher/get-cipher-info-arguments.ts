import * as crypto from "node:crypto";

const info = crypto.getCipherInfo as (...args: unknown[]) => unknown;

function show(label: string, call: () => unknown): void {
  try {
    const value = call();
    console.log(label, value === undefined ? "undefined" : JSON.stringify(value));
  } catch (error) {
    const { name, code, message } = error as NodeJS.ErrnoException;
    console.log(label, name, code, message);
  }
}

show("no argument", () => (crypto as any).getCipherInfo());
show("literal null", () => crypto.getCipherInfo(null as any));
show("literal null options", () => crypto.getCipherInfo("aes-128-cbc", null as any));

const names: [string, unknown][] = [
  ["undefined", undefined],
  ["null", null],
  ["object", {}],
  ["array", []],
  ["true", true],
  ["symbol", Symbol("x")],
  ["bigint", 5n],
  ["NaN", NaN],
  ["1.5", 1.5],
  ["-1", -1],
  ["nid", 427],
  ["empty", ""],
  ["unknown", "nope"],
];
for (const [label, name] of names) show(`name ${label}:`, () => info(name));

const options: [string, unknown][] = [
  ["undefined", undefined],
  ["null", null],
  ["number", 1],
  ["string", "x"],
  ["array", []],
  ["true", true],
  ["empty", {}],
  ["date", new Date(0)],
  ["map", new Map()],
  ["bytes", new Uint8Array(1)],
  ["keyLength string", { keyLength: "x" }],
  ["keyLength null", { keyLength: null }],
  ["keyLength 1.5", { keyLength: 1.5 }],
  ["keyLength -1", { keyLength: -1 }],
  ["keyLength 17", { keyLength: 17 }],
  ["keyLength 16", { keyLength: 16 }],
  ["ivLength null", { ivLength: null }],
  ["ivLength 12", { ivLength: 12 }],
];
for (const [label, value] of options) show(`options ${label}:`, () => info("aes-128-cbc", value));

show("both wrong:", () => info(null, null));
show("null name, wrong length:", () => info(null, { keyLength: "x" }));
show("null name, good length:", () => info(null, { keyLength: 16 }));
show("unknown name, null options:", () => info("nope", null));
show("unknown name, wrong length:", () => info("nope", { keyLength: "x" }));
