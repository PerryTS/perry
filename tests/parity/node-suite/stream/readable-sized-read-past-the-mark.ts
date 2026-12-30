import { Readable } from "node:stream";

// `read(n)` for more than the high-water mark raises the mark: the source is
// read on until the buffer holds what was asked for.
function run(size: number, mark: number, encoding: boolean, when: string): Promise<void> {
  return new Promise((done) => {
    let made = 0;
    const got: string[] = [];
    const source = new Readable({
      highWaterMark: mark,
      read() {
        const put = () => this.push(made < 5 ? `c${made++};` : null);
        if (when === "now") put();
        else if (when === "tick") process.nextTick(put);
        else setImmediate(put);
      },
    });
    if (encoding) source.setEncoding("utf8");
    source.on("readable", () => {
      let chunk;
      while ((chunk = source.read(size)) !== null) got.push(String(chunk));
    });
    source.on("end", () => {
      console.log(size, mark, encoding, when, source.readableHighWaterMark, got.join("|"));
      done();
    });
  });
}

for (const encoding of [true, false]) {
  for (const when of ["now", "tick", "immediate"]) {
    for (const mark of [1, 4]) {
      for (const size of [1, 2, 4, 5, 9]) await run(size, mark, encoding, when);
    }
  }
}
