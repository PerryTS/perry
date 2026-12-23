import { Transform, Writable } from "node:stream";

// `write` checks a truthy encoding before anything else, except in object mode.
const seen = (run: (log: (text: string) => void) => void) => {
  const out: string[] = [];
  try {
    run((text) => out.push(text));
  } catch (error: any) {
    out.push(`throws ${error.name} ${error.code} ${error.message}`);
  }
  return out.join(" ");
};
const text = (chunk: any) => (Buffer.isBuffer(chunk) ? `bytes ${chunk.toString("hex")}` : `string ${chunk}`);

for (const decodeStrings of [true, false]) {
  for (const encoding of ["hex", "HEX", "buffer", "BUFFER", "nope", "", null, undefined, 5, {}] as any[]) {
    for (const chunk of ["6b65", Buffer.from("hi")] as any[]) {
      const label = `${decodeStrings} ${JSON.stringify(encoding)} ${typeof chunk}:`;
      console.log("writable", label, seen((log) => {
        new Writable({
          decodeStrings,
          defaultEncoding: "latin1",
          write(value: any, name: any, done: any) { log(`${text(value)} ${name}`); done(); },
        }).write(chunk, encoding);
      }));
      console.log("transform", label, seen((log) => {
        new Transform({
          decodeStrings,
          transform(value: any, name: any, done: any) { log(`${text(value)} ${name}`); done(); },
        }).end(chunk, encoding);
      }));
    }
  }
}
new Writable({
  objectMode: true,
  write(value: any, name: any, done: any) { console.log("object mode", text(value), name); done(); },
}).write("6b65", "nope" as any);
