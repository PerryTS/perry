import { PassThrough, Readable, Transform, Writable } from "node:stream";

// A byte stream takes strings and views, `undefined` is no data, and any other
// chunk is an error: it is neither dropped nor taken for the end.
const show = (c: any) => (Buffer.isBuffer(c) ? `Buffer ${JSON.stringify(c.toString())}` : `${typeof c} ${String(c)}`);
const text = (e: any) => `${e.code}: ${e.message}`;
const wait = () => new Promise((done) => setTimeout(done, 4));
const bytes = new TextEncoder().encode("two");
const kinds: [string, any][] = [
  ["string", "two"],
  ["empty string", ""],
  ["Uint8Array", bytes],
  ["Uint16Array", new Uint16Array([0x4141])],
  ["DataView", new DataView(bytes.buffer)],
  ["ArrayBuffer", bytes.buffer],
  ["number", 5],
  ["false", false],
  ["object", { a: 1 }],
  ["undefined", undefined],
  ["null", null],
];
const watch = (stream: Readable, log: string[]) => {
  stream.on("data", (c) => log.push(show(c)));
  stream.on("end", () => log.push("end"));
  stream.on("error", (e) => log.push(text(e)));
};
for (const objectMode of [false, true]) {
  for (const [name, chunk] of kinds) {
    const pushed: string[] = [];
    const pushing = new Readable({ objectMode, read() {} });
    watch(pushing, pushed);
    pushing.push("one");
    pushing.push(chunk);
    if (chunk !== null) pushing.push(null);

    const transformed: string[] = [];
    const transform = new Transform({ objectMode, transform: (_c, _e, done) => done(null, chunk) });
    watch(transform, transformed);
    transform.end("a");

    const from: string[] = [];
    if (chunk !== null) watch(Readable.from([chunk], { objectMode }), from);

    const piped: string[] = [];
    const target = new Writable({ objectMode, write(c, _e, done) { piped.push(show(c)); done(); } });
    target.on("finish", () => piped.push("finish"));
    target.on("error", (e) => piped.push(text(e)));
    const source = new PassThrough({ objectMode: true });
    source.pipe(target);
    source.write("one");
    if (chunk !== null) source.write(chunk);
    source.end();

    await wait();
    console.log(objectMode ? "object mode" : "byte mode", name);
    console.log("  push:", pushed.join(" | "));
    console.log("  transform:", transformed.join(" | "));
    console.log("  from:", from.join(" | "));
    console.log("  pipe:", piped.join(" | "));
  }
}
