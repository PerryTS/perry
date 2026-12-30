import { Readable } from "node:stream";

// `destroy()` in a 'data' listener does not stop the flow that called it: what is
// buffered still comes, in front of 'error' and 'close'.
function watch(name: string, source: Readable, at: number, error?: Error): Promise<void> {
  return new Promise((done) => {
    const log: string[] = [];
    let count = 0;
    source.on("data", (chunk) => {
      log.push(String(chunk));
      if (count++ === at) source.destroy(error);
    });
    source.on("end", () => log.push("end"));
    source.on("error", (e) => log.push(e.message));
    source.on("close", () => {
      console.log(name, at, log.join());
      done();
    });
  });
}

function reading(mark: number, style: string, objectMode: boolean) {
  let made = 0;
  return new Readable({
    objectMode,
    highWaterMark: mark,
    read() {
      const put = () => this.push(made < 9 ? `c${made++}` : null);
      if (style === "now") put();
      else if (style === "tick") process.nextTick(put);
      else while (put());
    },
  });
}

for (const error of [undefined, new Error("stop")]) {
  for (const at of [0, 3]) {
    for (const mark of [1, 2, 5]) {
      for (const style of ["now", "tick", "all"]) {
        await watch(`${style} ${mark}`, reading(mark, style, true), at, error);
        await watch(`bytes ${style} ${mark}`, reading(mark, style, false), at, error);
      }
      const items = Array.from({ length: 9 }, (_, i) => `i${i}`);
      await watch(`from ${mark}`, Readable.from(items, { highWaterMark: mark }), at, error);
    }
  }
}
