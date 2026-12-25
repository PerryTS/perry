// Duplex.from and its sink share their fate: a sink that fails or closes early
// fails the Duplex, a destroyed Duplex takes its sink along, and it finishes
// when the sink has.
import { Duplex, Readable, Writable, pipeline } from "node:stream";

const settle = (ms = 40) => new Promise((resolve) => setTimeout(resolve, ms));
const watch = (stream: any) => {
  const seen: string[] = [];
  for (const event of ["error", "finish", "close"]) stream.on(event, (value: any) => seen.push(event + (value ? " " + value.message : "")));
  return seen;
};
const late = { write(_chunk: any, _encoding: any, callback: any) { setTimeout(callback, 1); } };
const options: [string, any][] = [
  ["good", {}],
  ["failing write", { write(_chunk: any, _encoding: any, callback: any) { callback(new Error("bad write")); } }],
  ["failing final", { final(callback: any) { callback(new Error("bad final")); } }],
  ["late failing final", { final(callback: any) { setTimeout(() => callback(new Error("bad final")), 2); } }],
  ["no final yet", { final() {} }],
  ["never closes", { emitClose: false }],
];
const forms: [string, (sink: any, source: any) => any][] = [
  ["sink", (sink) => Duplex.from(sink)],
  ["{ writable }", (sink) => Duplex.from({ writable: sink } as any)],
  ["pair", (sink, source) => Duplex.from({ readable: source, writable: sink } as any)],
];
const make = (form: (sink: any, source: any) => any, option: any = {}) => {
  const sink = new Writable({ objectMode: true, ...late, ...option });
  const source = new Readable({ objectMode: true, read() {} });
  source.on("error", () => {});
  const atSink = watch(sink);
  const duplex = form(sink, source);
  return { sink, source, duplex, atSink, atDuplex: watch(duplex) };
};

for (const [name, form] of forms) {
  // What the sink does with the last write.
  for (const [how, option] of options) {
    const { sink, duplex, atSink, atDuplex } = make(form, option);
    duplex.write("a");
    duplex.end("b");
    await settle();
    console.log(name, how + ":", atDuplex.join(), "| sink:", atSink.join(), "|", duplex.destroyed, duplex.writableFinished, sink.destroyed);
    if (how === "no final yet" || name === "pair") continue;
    const target = make(form, option);
    const result = await Promise.race([settle(500), new Promise((resolve) => pipeline(Readable.from(["a", "b"]), target.duplex, (error: any) => resolve(error ? error.message : "ok")))]);
    console.log(name, how, "pipeline:", result);
  }

  // The sink closes while nobody writes.
  for (const error of [undefined, new Error("gone")]) {
    const { sink, source, duplex, atSink, atDuplex } = make(form);
    sink.destroy(error);
    await settle();
    console.log(name, "sink destroyed", String(error) + ":", atDuplex.join(), "| sink:", atSink.join(), "|", duplex.destroyed, source.destroyed);
  }

  // The Duplex goes, idle or with a write on its way.
  for (const error of [undefined, new Error("mine")]) {
    for (const writing of [false, true]) {
      const { sink, source, duplex, atSink, atDuplex } = make(form);
      if (writing) duplex.write("a");
      duplex.destroy(error);
      await settle();
      console.log(name, "destroyed", writing, String(error) + ":", error ? atDuplex.join() : atDuplex.filter((event) => event === "close").join(), "| sink:", atSink.join(), "|", sink.destroyed, source.destroyed);
    }
  }

  // The sink was over before the call.
  for (const how of ["destroyed", "ended"]) {
    const sink = new Writable({ objectMode: true, ...late });
    if (how === "ended") sink.end(); else sink.destroy();
    await settle();
    const source = Readable.from(["r"]);
    const duplex = form(sink, source);
    const atDuplex = watch(duplex);
    let read = "";
    if (name === "pair") for await (const chunk of duplex) read += chunk;
    await settle();
    console.log(name, "of a sink already", how + ":", atDuplex.filter((event) => event !== "close").join(), duplex.writable, read);
  }
}

// Only the source of a pair fails, or closes early.
for (const error of [undefined, new Error("source failed")]) {
  const { sink, source, duplex, atSink, atDuplex } = make(forms[2][1]);
  source.destroy(error);
  await settle();
  console.log("source destroyed", String(error) + ":", atDuplex.join(), "| sink:", atSink.join(), "|", duplex.destroyed, sink.destroyed);
}
// Both sides of a pair end well.
const { source, duplex, atSink, atDuplex } = make(forms[2][1]);
let read = "";
duplex.on("data", (chunk: any) => { read += chunk; });
source.push("r");
source.push(null);
duplex.end("w");
await settle();
console.log("pair ends:", read, atDuplex.join(), "| sink:", atSink.join(), duplex.destroyed);
