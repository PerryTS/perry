// Which kinds of value `scrypt` takes as password and salt, and
// `generateKeyPair` as its type: every other kind throws Node's error.
import crypto from "node:crypto";
import { generateKeyPairSync, scrypt, scryptSync } from "node:crypto";

const bytes = Uint8Array.from([1, 2, 3, 4, 5, 6, 7, 8]);
const kinds: [string, any][] = [
  ["undefined", undefined], ["null", null], ["true", true], ["false", false],
  ["empty string", ""], ["short string", "pw"], ["long string", "a longer password"],
  ["non-ASCII string", "pä😀"], ["lone surrogate", "a\ud800b"],
  ["Buffer", Buffer.from("password")], ["empty Buffer", Buffer.alloc(0)], ["Uint8Array", bytes],
  ["subarray", bytes.subarray(2, 5)], ["Uint16Array", new Uint16Array([1, 2])],
  ["Float64Array", new Float64Array([0.1])], ["DataView", new DataView(bytes.buffer, 1, 3)],
  ["ArrayBuffer", bytes.buffer],
];

function show(name: string, run: () => any) {
  try {
    console.log(name, "->", run());
  } catch (e: any) {
    console.log(name, "->", e.name, e.code, e.message);
  }
}

const asValue: any = crypto.scryptSync;
const method: string = ["scrypt", "Sync"].join("");
for (const [name, value] of kinds) {
  show(`password ${name}`, () => scryptSync(value, "salt", 8, { N: 16 }).toString("hex"));
  show(`salt ${name}`, () => scryptSync("password", value, 8, { N: 16 }).toString("hex"));
  show(`password ${name}, as a value`, () => asValue(value, "salt", 8, { N: 16 }).toString("hex"));
  show(`salt ${name}, by name`, () => (crypto as any)[method]("password", value, 8, { N: 16 }).toString("hex"));
  show(`password ${name}, callback`, () => scrypt(value, "salt", 8, { N: 16 }, () => {}));
}
for (const [name, value] of kinds.slice(0, 9)) {
  show(`type ${name}`, () => typeof generateKeyPairSync(value));
  show(`type ${name}, callback`, () => crypto.generateKeyPair(value, {} as any, () => {}));
}

// The first argument that is wrong is the one the error names.
const wrong: any = null;
show("password before length", () => scryptSync(wrong, "salt", -1));
show("salt before length", () => scryptSync("password", wrong, -1));
show("length before options", () => scryptSync("password", "salt", -1, { N: 3 }));
show("options", () => scryptSync("password", "salt", 8, { N: 3 }));

// An option's getter runs before the bytes are read.
const changing = Buffer.from("password");
show("changed by a getter", () =>
  scryptSync(changing, "salt", 8, {
    get N() {
      changing.fill(0);
      return 16;
    },
  }).toString("hex"));

// The options are read and checked one after the other; a getter may allocate.
function watched(options: any): [any, string[]] {
  const read: string[] = [];
  const result: any = {};
  for (const name of ["N", "cost", "r", "blockSize", "p", "parallelization", "maxmem"]) {
    Object.defineProperty(result, name, {
      get() {
        read.push(name);
        const filler: string[] = [];
        for (let i = 0; i < 2000; i++) filler.push("part " + i);
        return filler.length === 2000 ? options[name] : undefined;
      },
    });
  }
  return [result, read];
}
for (const options of [
  {}, { N: 16 }, { cost: 16, blockSize: 8, parallelization: 1, maxmem: 1 << 20 }, { N: "x", cost: 2 },
  { N: 16, cost: "y" }, { N: 16, cost: 16 }, { N: 0, cost: 16 }, { r: "x", N: 16, p: 2, parallelization: 2 },
  { r: 8, blockSize: 8 }, { p: 1, parallelization: 1 }, { maxmem: -1 }, { N: 0, r: 0, p: 0, maxmem: 0 },
]) {
  const [value, read] = watched(options);
  show(`options ${JSON.stringify(options)}`, () => scryptSync("password", "salt", 8, value).toString("hex"));
  console.log(read.join(" "));
}
scrypt("password", "salt", 8, { N: 16 }, (error, key) => console.log("callback", error, key.toString("hex")));
