// write() checks a chunk and an encoding alike in every call shape,
// in byte mode and in object mode.
import { createSecretKey, generateKeyPairSync } from "node:crypto";
import { Writable } from "node:stream";

const { publicKey } = generateKeyPairSync("ec", { namedCurve: "P-256" });
const chunks: [string, unknown][] = [
  ["string", "ab"],
  ["empty string", ""],
  ["Buffer", Buffer.from("ab")],
  ["Uint16Array", new Uint16Array(2)],
  ["DataView", new DataView(new ArrayBuffer(3))],
  ["ArrayBuffer", new ArrayBuffer(3)],
  ["secret key", createSecretKey(Buffer.alloc(16))],
  ["public key", publicKey],
  ["number", 1],
  ["object", {}],
  ["undefined", undefined],
  ["null", null],
];
const noop = () => {};
// The arguments after the chunk.
const shapes: unknown[][] = [[], [noop], [undefined, noop], ["utf8", noop], ["bad"]];

for (const objectMode of [false, true]) {
  for (const [name, chunk] of chunks) {
    const results = shapes.map((rest) => {
      let written = "not written";
      const w: any = new Writable({
        objectMode,
        write(_chunk, _encoding, cb) {
          written = "written";
          cb();
        },
      });
      try {
        const result = w.write(chunk, ...rest);
        return `${result} ${written}`;
      } catch (e: any) {
        return `${e.code} ${written}`;
      }
    });
    console.log(objectMode ? "object" : "bytes", name, "|", results.join(" | "));
  }
}

const ended: any = new Writable({ write: (_c, _e, cb) => cb() });
ended.on("error", (e: any) => console.log("error", e.code));
ended.end();
console.log(ended.write("late", (e: any) => console.log("callback", e.code)));
try {
  ended.write(1, noop);
} catch (e: any) {
  console.log(e.code);
}
