// A source, sink, transformer or strategy callback that is no function is
// rejected by the constructor, for every kind of value. A falsy one counts as
// absent, except for transformer.start and a strategy's size.
const parse = (text: string): any => JSON.parse('{"v":' + text + "}").v;
const falsy = ["0", "-0", '""', "false", "null"];
const texts = [...falsy, '"abcde"', '"abcdefgh"', "5", "5000000000", "1.1", "-1.1", "-2.5e-310", "true", "{}", "[1]"];
const makes: Record<string, (v: any) => any> = {
  "source.start": (v) => new ReadableStream({ start: v }),
  "source.pull": (v) => new ReadableStream({ pull: v }),
  "source.cancel": (v) => new ReadableStream({ cancel: v }),
  "sink.start": (v) => new WritableStream({ start: v }),
  "sink.write": (v) => new WritableStream({ write: v }),
  "sink.close": (v) => new WritableStream({ close: v }),
  "sink.abort": (v) => new WritableStream({ abort: v }),
  "transformer.start": (v) => new TransformStream({ start: v }),
  "transformer.transform": (v) => new TransformStream({ transform: v }),
  "transformer.flush": (v) => new TransformStream({ flush: v }),
  "transformer.cancel": (v) => new TransformStream({ cancel: v } as any),
  "readable size": (v) => new ReadableStream({}, { size: v }),
  "writable size": (v) => new WritableStream({}, { size: v }),
};
for (const name of Object.keys(makes)) {
  for (const text of texts) {
    try {
      makes[name](parse(text));
      console.log(name, text, "made");
    } catch (e: any) {
      const bound = name === "source.start" || name === "sink.start";
      console.log(name, text, e.name, name.endsWith("start") ? "" : e.code, bound ? e.message : "");
    }
  }
  makes[name](undefined);
  if (!name.endsWith("size") && name !== "transformer.start") makes[name](NaN);
}
// An absent member leaves the default behaviour in place.
const plain = new TransformStream({ transform: 0, flush: "" } as any);
const plainWriter = plain.writable.getWriter();
plainWriter.write("through").then(() => plainWriter.close());
console.log(JSON.stringify(await plain.readable.getReader().read()));
const seen: string[] = [];
const transform = new TransformStream({
  start() { seen.push("start"); },
  transform(chunk, controller) { controller.enqueue(chunk + 1); },
  flush() { seen.push("flush"); },
}, { size: () => 1 });
const writer = transform.writable.getWriter();
const reader = transform.readable.getReader();
writer.write(1).then(() => writer.close());
console.log((await reader.read()).value, (await reader.read()).done, seen.join());
