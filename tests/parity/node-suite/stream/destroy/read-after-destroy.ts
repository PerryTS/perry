// A stream hands out nothing to a reader that comes after its destroy, also
// while its `_destroy` is still under way. A late push destroys it too.
import { PassThrough, Readable } from "node:stream";

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
type Step = (stream: any, log: string[]) => any;
const stops: Record<string, Step> = {
  "destroy(error)": (stream) => stream.destroy(new Error("cancelled")),
  "destroy()": (stream) => stream.destroy(),
  "late push": (stream) => stream.push("c"),
};
const readers: Record<string, Step> = {
  listener: (stream, log) => stream.on("data", (chunk: any) => log.push("data " + chunk)),
  pipe: (stream, log) => stream.pipe(new PassThrough().on("data", (chunk) => log.push("piped " + chunk))),
  "for await": async (stream, log) => {
    try {
      for await (const chunk of stream) log.push("item " + chunk);
      log.push("done");
    } catch (error: any) {
      log.push("throws " + (error.code ?? error.message));
    }
  },
};

for (const slow of [true, false])
  for (const [stop, end] of Object.entries(stops))
    for (const [reader, read] of Object.entries(readers))
      for (const later of [false, true]) {
        const log: string[] = [];
        const stream = new Readable({
          read() {},
          destroy(error, callback) { if (slow) setTimeout(callback, 20, error); else callback(error); },
        });
        for (const event of ["end", "close"]) stream.on(event, () => log.push(event));
        stream.on("error", (error: any) => log.push(error.code ?? error.message));
        for (const chunk of ["a", "b", null]) stream.push(chunk);
        end(stream, log);
        if (later) await wait(2);
        read(stream, log);
        await wait(40);
        console.log(slow ? "slow" : "sync", stop, reader, later ? "later:" : "at once:", log.join(", "));
      }
